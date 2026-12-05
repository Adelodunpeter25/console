//! Sidebar and window layout: visibility, width resizing, collapsed project
//! sections, and window-bounds persistence.

use std::rc::Rc;
use std::time::Duration;

use gpui::{Context, Window};

use super::{ConsoleDesktopApp, SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH};
use crate::persistence;

/// Minimum spacing between window-bounds writes. `maybe_persist_window_state`
/// runs every render but returns early unless the poll interval has elapsed;
/// the in-memory snapshot then short-circuits unchanged frames and this
/// debounce coalesces a continuous drag into one write per interval.
const WINDOW_SAVE_DEBOUNCE: Duration = Duration::from_millis(500);
/// Minimum spacing between workspace.json writes. Bursts (rapid tab
/// switching) coalesce: the first write goes out immediately, the rest set a
/// dirty flag flushed from the render loop (see `flush_workspaces_if_dirty`).
const WORKSPACES_SAVE_DEBOUNCE: Duration = Duration::from_millis(500);
/// Minimum spacing between sends of a chat's layout to its server.
const SESSION_LAYOUT_PUSH_DEBOUNCE: Duration = Duration::from_millis(500);
/// The shape of a saved layout this build writes and understands. Raise it when
/// a change would make an older build misread a layout; that build then leaves
/// the layout alone instead of showing a half-understood one.
const SESSION_LAYOUT_VERSION: u32 = 1;
/// Minimum spacing between render-loop window-bounds polls. The render path
/// has no OS move/resize callback in this gpui version, so each frame would
/// otherwise call `window.window_bounds()`; this keeps the poll to ~4Hz while
/// a drag still coalesces through [`WINDOW_SAVE_DEBOUNCE`].
const WINDOW_POLL_INTERVAL: Duration = Duration::from_millis(250);

fn total_tabs(node: &console_core::WorkspaceNode) -> usize {
    match node {
        console_core::WorkspaceNode::Leaf(leaf) => leaf.tabs.len(),
        console_core::WorkspaceNode::Split(split) => {
            total_tabs(&split.children[0]) + total_tabs(&split.children[1])
        }
    }
}

fn clean_root_for_workspace(
    root: &console_core::WorkspaceNode,
    project_id: &Option<String>,
) -> console_core::WorkspaceNode {
    let mut clean = root.clone();
    // A workspace must never persist tabs pointing at another folder.
    let before = total_tabs(&clean);
    console_ui::workspace::ops::retain_project_tabs(&mut clean, project_id);
    let after = total_tabs(&clean);
    if after < before {
        // A tab whose folder no longer matches its desk is dropped at write
        // time. Silent loss here is what made an earlier tab-loss bug look
        // like a save/restore failure.
        log::warn!(
            "workspace {} dropped {before} -> {after} tab(s) with a foreign folder",
            project_id.as_deref().unwrap_or("<none>"),
        );
    }
    clean
}

impl ConsoleDesktopApp {
    pub(crate) fn persist_layout(&self) {
        if !self.is_main_window {
            // Secondary "New Window" windows never persist layout; only the
            // main window's state survives restarts.
            return;
        }
        persistence::layout::save(persistence::PersistedLayoutState {
            sidebar_visible: self.sidebar_visible,
            sidebar_width: self.sidebar_width,
            active_workspace_id: Some(
                self.selected_project_id
                    .clone()
                    .unwrap_or_else(|| "__default__".to_string()),
            ),
            collapsed_projects: self.collapsed_projects.iter().cloned().collect(),
            pinned_collapsed: self.pinned_collapsed,
            workspaces_collapsed: self.workspaces_collapsed,
        });
    }

    pub fn persist_workspaces(&self) {
        // Only the main window's workspaces survive restarts (same rule as
        // `persist_layout`); secondaries skipping the write also avoids them
        // clobbering the main window's saved trees with their transient ones.
        if !self.is_main_window {
            return;
        }
        let Some((document, bytes)) = self.serialized_workspaces() else {
            return;
        };
        // Skip redundant writes: tab actions often persist without changes.
        if self
            .persisted_workspaces_bytes
            .borrow()
            .as_deref()
            .is_some_and(|last| last == bytes.as_slice())
        {
            return;
        }
        // The tree changed, so the chat's copy on its server is stale too. It is
        // sent from the render loop (`flush_session_layout_if_dirty`), which has
        // the context a network call needs.
        self.session_layout_dirty.set(true);
        // Coalesce bursts (rapid tab switching): at most one write per
        // interval, with a trailing flush from the render loop.
        let now = std::time::Instant::now();
        let too_soon = self
            .last_workspaces_persist
            .get()
            .is_some_and(|last| now.duration_since(last) < WORKSPACES_SAVE_DEBOUNCE);
        if too_soon {
            self.workspaces_dirty.set(true);
            return;
        }
        self.write_workspaces(document, bytes);
    }

    /// Render-loop trailing flush for throttled workspace saves. Called from
    /// `maybe_persist_window_state`, so a dirty tree is written at most one
    /// frame-batch after the burst ends.
    pub(crate) fn flush_workspaces_if_dirty(&self) {
        if !self.is_main_window || !self.workspaces_dirty.get() {
            return;
        }
        self.workspaces_dirty.set(false);
        let Some((document, bytes)) = self.serialized_workspaces() else {
            return;
        };
        if self
            .persisted_workspaces_bytes
            .borrow()
            .as_deref()
            .is_some_and(|last| last == bytes.as_slice())
        {
            return;
        }
        self.write_workspaces(document, bytes);
    }

    /// Everything persisted for one desk: its tab tree, the focused pane and tab,
    /// its folder, and the terminal and script state of that folder. The local
    /// workspace file and each chat's server layout both come from here, so the
    /// two can never store different things.
    fn persisted_desk(
        &self,
        desk: &Option<String>,
        root: &console_core::WorkspaceNode,
        focused_pane: Option<&String>,
    ) -> persistence::PersistedWorkspace {
        let wid = desk.clone().unwrap_or_else(|| "__default__".to_string());
        let clean_root = clean_root_for_workspace(root, desk);
        // Remembered split focus when still present, else the first leaf. The
        // top-level active tab follows that pane (not always the first).
        let pane_id = focused_pane
            .cloned()
            .filter(|id| clean_root.leaves().iter().any(|leaf| &leaf.id == id))
            .or_else(|| clean_root.first_leaf().map(|leaf| leaf.id.clone()));
        let active_tab_id = pane_id.as_deref().and_then(|pid| {
            clean_root
                .leaves()
                .into_iter()
                .find(|leaf| leaf.id == pid)
                .and_then(|leaf| leaf.active_tab_id.clone())
        });
        let proj_info = desk.as_ref().and_then(|key| {
            let pid = console_core::project_id_of_workspace_key(key);
            self.projects_iter().find(|p| p.id == pid)
        });
        // A worktree workspace's folder is its worktree, not the project's.
        let cwd = desk
            .as_ref()
            .and_then(|key| self.workspace_path_for_key(key))
            .or_else(|| proj_info.map(|p| p.path.clone()))
            .or_else(|| {
                // The desk on screen may be a chat with no project: its pane's folder.
                (desk == &self.selected_project_id)
                    .then(|| self.active_pane_target().1)
                    .flatten()
            });
        let (term_count, term_active_idx) = cwd
            .as_ref()
            .and_then(|c| self.right_sidebar_terminals_by_cwd.get(c))
            .map(|t| (Some(t.terminals.len()), Some(t.active_idx)))
            .or_else(|| {
                cwd.as_ref()
                    .and_then(|c| self.persisted_bottom_terminals.get(c))
                    .map(|&(count, idx)| (Some(count), Some(idx)))
            })
            .unwrap_or((None, None));
        let script_tabs = cwd
            .as_ref()
            .and_then(|c| self.right_sidebar_terminals_by_cwd.get(c))
            .and_then(|t| {
                if t.script_logs.is_empty() && t.active_script_log.is_none() {
                    None
                } else {
                    Some(persistence::PersistedScriptTabs {
                        open_script_ids: t.script_logs.clone(),
                        active_script_id: t.active_script_log.clone(),
                    })
                }
            })
            .or_else(|| {
                cwd.as_ref()
                    .and_then(|c| self.persisted_script_tabs.get(c).cloned())
            });
        persistence::PersistedWorkspace {
            id: wid,
            project_id: desk.clone(),
            cwd,
            name: proj_info.map(|p| p.name.clone()),
            root: clean_root,
            active_tab_id,
            active_pane_id: pane_id,
            bottom_terminal_tab_count: term_count,
            bottom_terminal_active_idx: term_active_idx,
            script_tabs,
        }
    }

    /// Serialize the persistable workspace document (compact JSON bytes), or
    /// `None` when serialization fails (nothing is written then).
    fn serialized_workspaces(&self) -> Option<(persistence::WorkspacesDocument, Vec<u8>)> {
        let mut workspaces_map = std::collections::HashMap::new();

        for (proj_id_opt, root) in &self.project_workspace_roots {
            let workspace = self.persisted_desk(
                proj_id_opt,
                root,
                self.project_active_panes.get(proj_id_opt),
            );
            workspaces_map.insert(workspace.id.clone(), workspace);
        }

        let current = self.persisted_desk(
            &self.selected_project_id,
            &self.workspace_root,
            self.active_pane_id.as_ref(),
        );
        workspaces_map.insert(current.id.clone(), current);

        let doc = persistence::WorkspacesDocument {
            version: 1,
            workspaces: workspaces_map.into_values().collect(),
        };
        let bytes = serde_json::to_vec(&doc).ok()?;
        Some((doc, bytes))
    }

    /// Record + write the workspace section.
    fn write_workspaces(&self, document: persistence::WorkspacesDocument, bytes: Vec<u8>) {
        *self.persisted_workspaces_bytes.borrow_mut() = Some(bytes);
        self.last_workspaces_persist
            .set(Some(std::time::Instant::now()));
        persistence::save_workspaces(document);
    }

    /// Collapse or expand a sidebar project section (`project id`, or "none"
    /// for sessions without a project).
    pub fn toggle_sidebar_project(&mut self, project_key: String, cx: &mut Context<Self>) {
        let collapsed = Rc::make_mut(&mut self.collapsed_projects);
        if !collapsed.remove(&project_key) {
            collapsed.insert(project_key);
        }
        self.persist_layout();
        cx.notify();
    }

    pub fn toggle_sidebar_pinned(&mut self, cx: &mut Context<Self>) {
        self.pinned_collapsed = !self.pinned_collapsed;
        self.persist_layout();
        cx.notify();
    }

    pub fn toggle_sidebar_workspaces(&mut self, cx: &mut Context<Self>) {
        self.workspaces_collapsed = !self.workspaces_collapsed;
        self.persist_layout();
        cx.notify();
    }

    pub fn toggle_left_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_visible = !self.sidebar_visible;
        self.persist_layout();
        cx.notify();
    }

    pub fn begin_sidebar_resize(&mut self, start_x: f32) {
        self.sidebar_resize_start = Some((start_x, self.sidebar_width));
    }

    pub fn resize_sidebar(&mut self, current_x: f32) -> bool {
        let Some((start_x, start_width)) = self.sidebar_resize_start else {
            return false;
        };
        let width = (start_width + current_x - start_x).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
        if (self.sidebar_width - width).abs() < 0.5 {
            return false;
        }
        self.sidebar_width = width;
        true
    }

    pub fn finish_sidebar_resize(&mut self) -> bool {
        if self.sidebar_resize_start.take().is_some() {
            self.persist_layout();
            true
        } else {
            false
        }
    }

    pub fn begin_split_resize(
        &mut self,
        split_id: String,
        direction: console_core::SplitDirection,
        start_pos: gpui::Point<gpui::Pixels>,
        window: &Window,
    ) {
        let sizes = console_ui::workspace::find_split_sizes(&self.workspace_root, &split_id)
            .unwrap_or([50.0, 50.0]);
        let viewport_size = window.viewport_size();
        self.split_resize = Some((split_id, direction, start_pos, sizes, viewport_size));
    }

    pub fn resize_split_drag(&mut self, current_pos: gpui::Point<gpui::Pixels>) -> bool {
        let Some((split_id, direction, start_pos, start_sizes, viewport_size)) =
            self.split_resize.clone()
        else {
            return false;
        };

        let delta_percent = match direction {
            console_core::SplitDirection::Horizontal => {
                let avail_width = (f32::from(viewport_size.width) - self.sidebar_width).max(100.0);
                let delta_px = f32::from(current_pos.x - start_pos.x);
                (delta_px / avail_width) * 100.0
            }
            console_core::SplitDirection::Vertical => {
                let avail_height = f32::from(viewport_size.height).max(100.0);
                let delta_px = f32::from(current_pos.y - start_pos.y);
                (delta_px / avail_height) * 100.0
            }
        };

        let new_size_0 = (start_sizes[0] + delta_percent).clamp(10.0, 90.0);
        console_ui::workspace::resize_split(&mut self.workspace_root, &split_id, new_size_0)
    }

    pub fn finish_split_resize(&mut self) -> bool {
        self.split_resize.take().is_some()
    }

    /// Track the window frame for persistence. Called every render via
    /// [`Self::maybe_persist_window_state`]: an unchanged frame costs one
    /// `Copy` struct comparison and no I/O; a changed frame is written at most
    /// once per [`WINDOW_SAVE_DEBOUNCE`], with the trailing timer always
    /// flushing the newest captured bounds.
    pub fn persist_window_state(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(state) = persistence::window::capture(window) else {
            return;
        };
        crate::window::update_active_window_bounds(state.bounds());
        if !self.is_main_window {
            // Secondary windows track bounds for cascade offsets only; they
            // never overwrite the persisted main-window frame.
            return;
        }
        if self.saved_window_state == Some(state) {
            return;
        }
        if self.pending_window_state == Some(state) {
            return;
        }
        let first_pending = self.pending_window_state.is_none();
        self.pending_window_state = Some(state);
        if !first_pending {
            // A flush is already scheduled; it will pick up this newer frame.
            return;
        }
        cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(WINDOW_SAVE_DEBOUNCE).await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, _| this.flush_pending_window_state());
                }
            });
        })
        .detach();
    }

    /// Render-loop entry point for window persistence. Throttles the
    /// `window.window_bounds()` poll to [`WINDOW_POLL_INTERVAL`] so idle
    /// frames skip the OS call entirely; bounds checks themselves stay in
    /// [`Self::persist_window_state`].
    pub fn maybe_persist_window_state(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Trailing flush for throttled workspace saves; runs at the render
        // loop's poll cadence so bursts settle without extra timers.
        self.flush_workspaces_if_dirty();
        self.flush_session_layout_if_dirty(cx);
        let now = std::time::Instant::now();
        let too_soon = self
            .last_window_poll
            .is_some_and(|last| now.duration_since(last) < WINDOW_POLL_INTERVAL);
        if too_soon {
            return;
        }
        self.last_window_poll = Some(now);
        self.persist_window_state(window, cx);
    }

    /// Write every debounced section now. Runs before the process exits, where
    /// the render loop will not get another frame to flush them.
    pub(crate) fn flush_state_for_exit(&mut self) {
        if !self.is_main_window {
            return;
        }
        self.flush_pending_window_state();
        self.persist_layout();
        self.workspaces_dirty.set(false);
        let Some((document, bytes)) = self.serialized_workspaces() else {
            return;
        };
        let unchanged = self
            .persisted_workspaces_bytes
            .borrow()
            .as_deref()
            .is_some_and(|last| last == bytes.as_slice());
        if !unchanged {
            self.write_workspaces(document, bytes);
        }
    }

    /// Send the desk on screen to the server of the chat that owns it, so any
    /// device opening that chat gets the same tabs, folder, terminals and
    /// scripts. Skipped when the server already holds exactly this.
    pub(crate) fn save_current_session_layout(&mut self, cx: &mut Context<Self>) {
        // The chat the desk belongs to, not whichever chat was selected last:
        // with split panes those can differ.
        let Some(session_id) = self
            .workspace_chat()
            .map(|(_, session_id)| session_id.to_owned())
            .or_else(|| self.selected_session_id.clone())
        else {
            return;
        };
        // Resolved now: the layout belongs to the server the chat lives on.
        let Some(env_id) = self.env_id_for_session(&session_id) else {
            return;
        };
        let Some(url) = self.env_url(&env_id) else {
            return;
        };
        let persisted = self.persisted_desk(
            &self.selected_project_id,
            &self.workspace_root,
            self.active_pane_id.as_ref(),
        );
        let key = (env_id.clone(), session_id.clone());
        if self.session_layouts_restoring.borrow().contains(&key) {
            return;
        }
        let unsent = self.session_layouts_pending.borrow().contains(&key);
        if !unsent && self.session_layouts_cache.get(&key) == Some(&persisted) {
            return;
        }
        let Ok(layout_json) = serde_json::to_string(&persisted) else {
            return;
        };
        self.session_layouts_cache.insert(key.clone(), persisted);
        self.session_layouts_pending
            .borrow_mut()
            .insert(key.clone());
        cx.spawn(async move |entity, cx| {
            let client = super::environments::client_for_env(&key.0, &url).await;
            match client
                .sessions
                .put_layout(&key.1, SESSION_LAYOUT_VERSION, &layout_json)
                .await
            {
                Ok(_) => {
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, _| {
                                this.session_layouts_pending.borrow_mut().remove(&key);
                            });
                        }
                    });
                }
                Err(err) => {
                    // Stays pending: the copy on screen is the newer one, and the
                    // next change sends it again.
                    log::warn!("Failed to save session layout for {}: {err}", key.1);
                }
            }
        })
        .detach();
    }

    /// Render-loop flush for `session_layout_dirty`: at most one request per
    /// half second, with a timer so the last change of a burst is never left
    /// waiting for another repaint.
    pub(crate) fn flush_session_layout_if_dirty(&mut self, cx: &mut Context<Self>) {
        if !self.is_main_window || !self.session_layout_dirty.get() {
            return;
        }
        let wait = self
            .last_session_layout_push
            .get()
            .and_then(|last| SESSION_LAYOUT_PUSH_DEBOUNCE.checked_sub(last.elapsed()));
        if let Some(wait) = wait {
            if !self.session_layout_timer_pending.replace(true) {
                cx.spawn(async move |entity, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.session_layout_timer_pending.set(false);
                                this.flush_session_layout_if_dirty(cx);
                            });
                        }
                    });
                })
                .detach();
            }
            return;
        }
        self.session_layout_dirty.set(false);
        self.last_session_layout_push
            .set(Some(std::time::Instant::now()));
        self.save_current_session_layout(cx);
    }

    /// Put a saved layout on screen for `session_id`.
    ///
    /// The chat has to stay visible: a saved tree can lack its tab or hold it
    /// in a different pane, and transcripts are per pane, so after the swap the
    /// chat is made present and its messages are loaded into the pane that now
    /// shows it.
    pub(crate) fn apply_persisted_session_layout(
        &mut self,
        session_id: &str,
        persisted: persistence::PersistedWorkspace,
        reload: bool,
        cx: &mut Context<Self>,
    ) {
        if self.selected_session_id.as_deref() != Some(session_id) {
            return;
        }
        if console_ui::workspace::ops::is_workspace_empty(&persisted.root) {
            return;
        }
        // A layout from another folder must never replace this one.
        if persisted.project_id != self.selected_project_id {
            return;
        }
        if persisted.root == self.workspace_root {
            return;
        }
        // The folder's terminal and script state travels with the layout. It is
        // taken only when this device holds none of its own for that folder.
        if let Some(cwd) = persisted.cwd.clone()
            && !self.right_sidebar_terminals_by_cwd.contains_key(&cwd)
        {
            if let (Some(count), Some(active)) = (
                persisted.bottom_terminal_tab_count,
                persisted.bottom_terminal_active_idx,
            ) {
                self.persisted_bottom_terminals
                    .entry(cwd.clone())
                    .or_insert((count, active));
            }
            if let Some(scripts) = persisted.script_tabs.clone() {
                self.persisted_script_tabs.entry(cwd).or_insert(scripts);
            }
        }
        let pane_before = self.active_pane_id.clone();
        self.workspace_root = persisted.root;
        console_ui::workspace::ops::retain_project_tabs(
            &mut self.workspace_root,
            &self.selected_project_id,
        );

        let tab_id = format!("chat:{session_id}");
        let chat_pane = self
            .workspace_root
            .leaves()
            .iter()
            .find(|leaf| leaf.tabs.iter().any(|t| t.id() == tab_id))
            .map(|leaf| leaf.id.clone());
        let saved_pane = persisted.active_pane_id.filter(|pane_id| {
            self.workspace_root
                .leaves()
                .iter()
                .any(|l| &l.id == pane_id)
        });
        match chat_pane {
            Some(pane_id) => {
                console_ui::workspace::ops::select_tab(&mut self.workspace_root, &pane_id, &tab_id);
                // The saved focus is kept only when it already shows this chat.
                self.active_pane_id = Some(saved_pane.filter(|p| p == &pane_id).unwrap_or(pane_id));
            }
            None => {
                self.active_pane_id =
                    saved_pane.or_else(|| self.workspace_root.first_leaf().map(|l| l.id.clone()));
                let title = self
                    .sessions_iter()
                    .find(|s| s.id == session_id)
                    .map(|s| console_core::SessionHeaderExt::display_title(s).to_string())
                    .unwrap_or_else(|| "Chat".to_string());
                self.open_chat_tab(session_id.to_string(), title, cx);
            }
        }
        self.sync_workspace_webviews(cx);
        self.persist_workspaces();
        // A caller that loads the chat itself right after passes `reload: false`.
        // Otherwise the load that already ran went to the pane that existed
        // before the swap, which is not the one showing the chat any more.
        if reload && self.active_pane_id != pane_before {
            self.load_session_messages(session_id.to_string(), cx);
        }
        cx.notify();
    }

    pub(crate) fn restore_session_layout(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let Some(env_id) = self.env_id_for_session(session_id) else {
            return;
        };
        let Some(url) = self.env_url(&env_id) else {
            return;
        };
        let key = (env_id.clone(), session_id.to_string());
        if let Some(cached) = self.session_layouts_cache.get(&key).cloned() {
            self.apply_persisted_session_layout(session_id, cached, false, cx);
        }
        // Nothing may be sent for this chat until its saved layout has been read.
        self.session_layouts_restoring
            .borrow_mut()
            .insert(key.clone());
        let sid = session_id.to_string();
        cx.spawn(async move |entity, cx| {
            let client = super::environments::client_for_env(&key.0, &url).await;
            let fetched = client.sessions.get_layout(&sid).await;
            let _ = cx.update(|cx| {
                let Some(app) = entity.upgrade() else {
                    return;
                };
                app.update(cx, |this, cx| {
                    this.session_layouts_restoring.borrow_mut().remove(&key);
                    // This device has a newer layout the server has not confirmed
                    // yet: the server's copy is the stale one.
                    let local_newer = this.session_layouts_pending.borrow().contains(&key);
                    if !local_newer
                        && let Ok(Some(layout)) = fetched
                        // A newer build wrote this one. Reading it with an older
                        // idea of the shape could drop or move tabs, so it stays
                        // untouched and this device keeps its own.
                        && layout.version <= SESSION_LAYOUT_VERSION
                        && let Ok(persisted) =
                            serde_json::from_str::<persistence::PersistedWorkspace>(
                                &layout.layout_json,
                            )
                    {
                        this.session_layouts_cache
                            .insert(key.clone(), persisted.clone());
                        // Applied only while the chat is still the one on screen.
                        if this.selected_session_id.as_deref() == Some(sid.as_str()) {
                            this.apply_persisted_session_layout(&sid, persisted, true, cx);
                        }
                    }
                    // The server had none, or it could not be read: what is on
                    // screen is now the layout to keep, so send it.
                    this.session_layout_dirty.set(true);
                });
            });
        })
        .detach();
    }

    fn flush_pending_window_state(&mut self) {
        if let Some(state) = self.pending_window_state.take() {
            persistence::window::save(state);
            self.saved_window_state = Some(state);
            // Same no-re-read rule as `persist_layout`: every field comes
            // from live state, including the bottom-split fields.
            self.persist_layout();
        }
    }
}
