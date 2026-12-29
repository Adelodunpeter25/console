use std::rc::Rc;

use console_core::WorkspaceTabConfig;
use console_ui::workspace::{WorkspaceDrag, ops as workspace_ops};
use gpui::{Context, Focusable as _, Window};

use crate::state::app::ConsoleDesktopApp;

/// A chat that was just deleted or settled, and the desk it had.
pub(crate) struct ClosedChat {
    session_id: String,
    desk: Option<String>,
}

impl ConsoleDesktopApp {
    /// Close a tab and synchronize the pane's selected session, composer, and
    /// transcript. All close entry points use this so the tab-bar button and
    /// keyboard shortcut cannot drift apart.
    pub fn close_tab_and_sync_pane(&mut self, pane_id: &str, tab_id: &str, cx: &mut Context<Self>) {
        let previous_session = self.active_session_for_pane(pane_id);

        if let Some(session_id) = previous_session.as_deref() {
            let input = self.composer_for_pane(pane_id).read(cx);
            let text = input.content().to_string();
            let mentions = input.mentions().to_vec();
            let context_files = input.context_files().to_vec();
            let attachments = self.attachments_for_pane(pane_id);
            let annotations = self.annotations_for_pane(pane_id);
            self.commit_draft_to_sidebar_with_context(
                session_id,
                &text,
                &mentions,
                &context_files,
                &attachments,
                &annotations,
                cx,
            );
        }

        // Snapshot the chat this pane is showing, not the one the active pane
        // happens to show: the tab can be closed in a pane that is not the
        // active one.
        self.save_pane_scroll_position(pane_id, cx);
        self.close_workspace_tab(pane_id, tab_id, cx);
        self.active_pane_id = Some(pane_id.to_string());
        if let Some(leaf) = self
            .workspace_root
            .leaves()
            .into_iter()
            .find(|l| l.id == pane_id)
        {
            // Closing a chat tab parks its workspace when other tabs remain, so
            // its emptied pane stays: removing it would collapse the saved
            // layout and the chat would reopen beside the file, not left of it.
            let parking = tab_id.starts_with("chat:")
                && !workspace_ops::is_workspace_empty(&self.workspace_root);
            if leaf.tabs.is_empty() && self.workspace_root.leaves().len() > 1 && !parking {
                console_ui::workspace::ops::close_pane(&mut self.workspace_root, pane_id);
                self.carry_staged_comments(pane_id, cx);
                if let Some((chat_pane, _)) = self.workspace_chat() {
                    self.active_pane_id = Some(chat_pane.to_owned());
                }
            }
        }
        self.clear_project_if_workspace_empty();
        if let Some(closed) = tab_id.strip_prefix("chat:") {
            console_ui::chat::reset_session_cards(closed);
            console_ui::chat::reset_session_mcp_app_cards(closed);
            console_ui::chat::reset_session_media_cards(closed);
            self.park_workspace_if_chatless(cx);
        }
        self.save_current_session_layout(cx);

        let next_session = self.active_session_for_pane(pane_id);
        let transcript = self.transcript_for_pane(pane_id);

        if next_session == previous_session {
            self.refresh_file_tree(cx);
            self.sync_workspace_webviews(cx);
            cx.notify();
            return;
        }

        match next_session {
            Some(session_id) => {
                self.selected_session_id = Some(session_id.clone());
                self.sidebar_draft_ids.remove(&session_id);
                self.restore_draft_for_pane(pane_id, Some(&session_id), cx);
                // Keep the previous transcript visible until the new load
                // succeeds. A failed request must not strand the pane empty.
                self.load_session_messages_for_pane(pane_id.to_string(), session_id, cx);
            }
            None => {
                self.selected_session_id = None;
                self.restore_draft_for_pane(pane_id, None, cx);
                transcript.update(cx, |t, cx| {
                    t.set_turns(Vec::new(), cx);
                    t.clear_session_changes(cx);
                });
            }
        }

        self.refresh_file_tree(cx);
        self.sync_workspace_webviews(cx);
        cx.notify();
    }

    /// Closing a chat tab by hand must not leave its file, terminal and browser
    /// splits on screen. When the workspace still has other tabs but no chat,
    /// park it whole under its key — terminals keep running, nothing is closed
    /// — and show a clean desk. Opening the chat again brings it back. Settling
    /// or deleting the chat is what actually ends the workspace.
    fn park_workspace_if_chatless(&mut self, cx: &mut Context<Self>) {
        if self.workspace_chat().is_some()
            || workspace_ops::is_workspace_empty(&self.workspace_root)
        {
            return;
        }
        let Some(key) = self.selected_project_id.clone() else {
            return;
        };
        self.remember_active_pane();
        self.workspace_root = workspace_ops::switch_desk(
            &mut self.project_workspace_roots,
            &self.workspace_root,
            &Some(key.clone()),
            &None,
        );
        self.selected_project_id = None;
        for state in self.workspace_pane_states.values_mut() {
            if state.selected_project_id.as_deref() == Some(key.as_str()) {
                state.selected_project_id = None;
                state.branches = Rc::from([]);
                state.branch_loaded = true;
                state.branch_is_git_repository = false;
                state.branch_cwd = None;
            }
        }
        self.restore_active_pane(&None);
        self.persist_layout();
        self.persist_workspaces();
        self.sync_workspace_webviews(cx);
    }

    /// Once the last tab in every pane is closed the workspace is back to its
    /// empty state, so no project stays selected: otherwise New Terminal, New
    /// Chat and the pickers keep acting on a project the user has left behind.
    /// Clears the global selection and every pane's own, which would otherwise
    /// win over the global one.
    fn clear_project_if_workspace_empty(&mut self) {
        if !workspace_ops::is_workspace_empty(&self.workspace_root) {
            return;
        }
        let had_selection = self.selected_project_id.is_some()
            || self
                .workspace_pane_states
                .values()
                .any(|state| state.selected_project_id.is_some());
        if !had_selection {
            return;
        }
        self.selected_project_id = None;
        for state in self.workspace_pane_states.values_mut() {
            state.selected_project_id = None;
            state.branches = Rc::from([]);
            state.branch_loaded = true;
            state.branch_is_git_repository = false;
            // Otherwise a reopen against the same cwd looks already-loaded and
            // the header apply skips re-fetching these cleared branches.
            state.branch_cwd = None;
        }
        self.persist_layout();
        self.persist_workspaces();
    }

    /// Close every chat tab for a session (e.g. when it is settled), wherever
    /// it lives. Active-workspace closes use the normal close path so pane
    /// selection, drafts, and transcripts stay in sync.
    pub fn close_session_chat_tabs(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let tab_id = format!("chat:{session_id}");
        // Cloned first: closing mutates the tree.
        let mut active_closes: Vec<String> = Vec::new();
        for leaf in self.workspace_root.leaves() {
            for tab in &leaf.tabs {
                if matches!(
                    tab,
                    WorkspaceTabConfig::Chat {
                        session_id: owner, ..
                    } if owner == session_id
                ) {
                    active_closes.push(leaf.id.clone());
                }
            }
        }
        for pane_id in active_closes {
            self.close_tab_and_sync_pane(&pane_id, &tab_id, cx);
        }
        // Stashed workspace trees: drop the tab there too.
        for root in self.project_workspace_roots.values_mut() {
            console_ui::workspace::ops::close_matching_tabs(root, |tab| tab.id() == tab_id);
        }
        self.persist_workspaces();
        cx.notify();
    }

    /// Close a tab in a pane. Returns the newly active tab id, if any.
    pub fn close_workspace_tab(
        &mut self,
        pane_id: &str,
        tab_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let closed_tab = workspace_ops::find_tab(&self.workspace_root, tab_id);
        let res = workspace_ops::close_tab(&mut self.workspace_root, pane_id, tab_id);
        if let Some(new_active_id) = &res
            && let Some(leaf) = self.workspace_root.leaf_mut(pane_id)
            && let Some(tab) = leaf.tabs.iter_mut().find(|tab| tab.id() == *new_active_id)
        {
            tab.set_last_active_at_ms(Some(chrono::Utc::now().timestamp_millis()));
        }
        // Evict from stashed workspace caches too, or a closed tab outlives
        // its close in memory while disk already dropped it.
        for root in self.project_workspace_roots.values_mut() {
            workspace_ops::close_matching_tabs(root, |tab| tab.id() == tab_id);
        }
        if let Some(tab) = closed_tab {
            self.dispose_closed_tab(&tab, cx);
        }
        self.trim_file_caches(cx);
        self.persist_workspaces();
        res
    }

    /// Close every tab matching `predicate` across all panes.
    pub fn close_matching_workspace_tabs(
        &mut self,
        predicate: impl Fn(&WorkspaceTabConfig) -> bool,
        cx: &mut Context<Self>,
    ) {
        let closed: Vec<WorkspaceTabConfig> = self
            .workspace_root
            .leaves()
            .iter()
            .flat_map(|leaf| leaf.tabs.iter())
            .filter(|tab| predicate(tab))
            .cloned()
            .collect();
        workspace_ops::close_matching_tabs(&mut self.workspace_root, predicate);
        for tab in &closed {
            self.dispose_closed_tab(tab, cx);
        }
        self.trim_file_caches(cx);
        self.persist_workspaces();
    }

    /// Close the Computer and Devices surface of any server that no open tab
    /// uses any more. A tab's desk key names its server, so the tabs decide
    /// which servers still need a surface.
    pub(crate) fn close_unused_server_views(&mut self, cx: &mut Context<Self>) {
        let mut computer_servers = std::collections::HashSet::new();
        let mut device_servers = std::collections::HashSet::new();
        let mut roots: Vec<&console_core::WorkspaceNode> = vec![&self.workspace_root];
        roots.extend(self.project_workspace_roots.values());
        for root in roots {
            for leaf in root.leaves() {
                for tab in &leaf.tabs {
                    let server = tab
                        .project_id()
                        .and_then(console_core::server_id_of_workspace_key)
                        .map(str::to_owned)
                        .unwrap_or_default();
                    match tab {
                        WorkspaceTabConfig::Computer { .. } => {
                            computer_servers.insert(server);
                        }
                        WorkspaceTabConfig::Device { .. } => {
                            device_servers.insert(server);
                        }
                        _ => {}
                    }
                }
            }
        }
        let stale: Vec<String> = self
            .computer_views
            .keys()
            .filter(|server| !computer_servers.contains(*server))
            .cloned()
            .collect();
        for server in stale {
            if let Some(view) = self.computer_views.remove(&server) {
                view.update(cx, |view, cx| view.close(cx));
                // GPUI focus stays on the dropped viewer's handle, which
                // swallows keystrokes meant for the composer.
                let entity = cx.entity().downgrade();
                cx.defer(move |cx| {
                    if let Some(window) = cx.active_window() {
                        let _ = window.update(cx, |_, window, cx| {
                            if view.focus_handle(cx).is_focused(window)
                                && let Some(app) = entity.upgrade()
                            {
                                app.update(cx, |this, cx| this.focus_composer(window, cx));
                            }
                        });
                    }
                });
            }
        }
        let stale: Vec<String> = self
            .device_views
            .keys()
            .filter(|server| !device_servers.contains(*server))
            .cloned()
            .collect();
        for server in stale {
            if let Some(view) = self.device_views.remove(&server) {
                view.update(cx, |view, cx| view.close(cx));
            }
        }
    }

    /// Close and forget every browser view that no workspace references — not
    /// the open one, nor any stashed project workspace. A tab can leave the
    /// tree without going through `dispose_closed_tab` (e.g. a removed
    /// project's whole stashed workspace is discarded), which would otherwise
    /// leave its hidden webview running until restart. Closing is the same
    /// deferred teardown a normal tab close uses.
    pub(crate) fn sweep_unreferenced_browser_views(&mut self, cx: &mut Context<Self>) {
        let mut referenced: std::collections::HashSet<String> =
            workspace_ops::browser_ids(&self.workspace_root)
                .into_iter()
                .collect();
        for root in self.project_workspace_roots.values() {
            referenced.extend(workspace_ops::browser_ids(root));
        }
        let orphans: Vec<String> = self
            .browser_views
            .keys()
            .filter(|id| !referenced.contains(*id))
            .cloned()
            .collect();
        for id in orphans {
            if let Some(view) = self.browser_views.remove(&id) {
                view.update(cx, |browser, cx| browser.close(cx));
            }
        }
    }

    /// Name a chat that is being deleted or settled for
    /// [`Self::sweep_dead_workspaces`]. Read before the chat leaves the lists.
    pub(crate) fn closed_chat(&self, session_id: &str) -> ClosedChat {
        let desk = self
            .find_session(session_id)
            .and_then(|session| self.workspace_key_for_header(session))
            .or_else(|| {
                self.project_workspace_roots
                    .keys()
                    .filter_map(|key| key.as_deref())
                    .chain(self.selected_project_id.as_deref())
                    .find(|key| console_core::session_id_of_workspace_key(key) == Some(session_id))
                    .map(str::to_owned)
            });
        ClosedChat {
            session_id: session_id.to_owned(),
            desk,
        }
    }

    /// Whether a desk that no listed chat maps to is really done with. When its
    /// server listed every chat, it is. Otherwise its chat may just be missing
    /// from the list, so the chat has to be known deleted or settled, with no
    /// other chat open on the desk.
    fn desk_is_dead(&self, key: &str, closed: Option<&ClosedChat>) -> bool {
        let listed_whole = match console_core::server_id_of_workspace_key(key) {
            Some(server) => !self.partial_session_lists.contains(server),
            None => self.partial_session_lists.is_empty(),
        };
        if listed_whole {
            return true;
        }
        let settled = |session_id: &str| {
            self.find_session(session_id)
                .is_some_and(|session| session.settled_at.is_some())
        };
        let chat_closed = closed.is_some_and(|chat| chat.desk.as_deref() == Some(key))
            || self.sessions_iter().any(|session| {
                session.settled_at.is_some()
                    && self.workspace_key_for_header(session).as_deref() == Some(key)
            });
        let root = if self.selected_project_id.as_deref() == Some(key) {
            Some(&self.workspace_root)
        } else {
            self.project_workspace_roots.get(&Some(key.to_owned()))
        };
        let other_chat_open = root.is_some_and(|root| {
            root.leaves().iter().any(|leaf| {
                leaf.tabs.iter().any(|tab| {
                    matches!(tab, WorkspaceTabConfig::Chat { session_id, .. }
                        if closed.is_none_or(|chat| chat.session_id != *session_id)
                            && !settled(session_id))
                })
            })
        });
        chat_closed && !other_chat_open
    }

    /// Drop every workspace that no live chat maps to — a worktree whose
    /// checkout (or all its chats) was deleted, or a chat desk whose chat is
    /// gone — and with it that workspace's tabs, terminals, split layout and
    /// remembered state. If the workspace on screen is one of them, fall back
    /// to the project's own desk.
    /// Skipped until projects have loaded: a chat started inside an existing
    /// worktree is only recognised as a worktree chat once its project's
    /// folder is known, and sweeping earlier would discard live workspaces.
    /// `closed` is the chat whose delete or settle led here, if one did.
    pub(crate) fn sweep_dead_workspaces(
        &mut self,
        closed: Option<ClosedChat>,
        cx: &mut Context<Self>,
    ) {
        if self.projects_iter().next().is_none() {
            return;
        }
        // "No live chat maps to this desk" is only true once every saved server
        // has answered: one that is slow or offline at launch reports no chats,
        // and its desks — with their tabs and terminals — would be swept as
        // dead. Callers that fire before a full load are not sweeping anything
        // real, so leave the desks alone until then.
        if self.servers_still_unanswered() {
            return;
        }
        let live: std::collections::HashSet<String> = self
            .sessions_iter()
            // A settled chat is filed away, and its workspace with it.
            .filter(|session| session.settled_at.is_none())
            .filter_map(|session| self.workspace_key_for_header(session))
            .collect();
        let mut candidates: Vec<&str> = self
            .project_workspace_roots
            .keys()
            .filter_map(|key| key.as_deref())
            .collect();
        if let Some(current) = self.selected_project_id.as_deref() {
            candidates.push(current);
        }
        let mut dead = console_core::dead_worktree_workspace_keys(candidates, &live);
        // Session-scoped desks die with their chat: once no live chat maps to
        // the key any more, the workspace (and its terminals) go too.
        dead.extend(
            self.project_workspace_roots
                .keys()
                .filter_map(|key| key.as_deref())
                .filter(|key| console_core::is_session_workspace_key(key) && !live.contains(*key))
                .map(str::to_owned),
        );
        dead.retain(|key| self.desk_is_dead(key, closed.as_ref()));
        dead.sort();
        dead.dedup();
        let migrated = self.has_stale_project_chat_tabs();
        if dead.is_empty() && !migrated {
            return;
        }

        // Chat tabs parked on bare project desks are leftovers from before
        // the per-chat switch: every live session opens into its own desk,
        // so close them here on later sweeps.
        if migrated {
            let is_bare_project = |key: Option<&str>| {
                key.is_some_and(|k| {
                    !console_core::is_session_workspace_key(k)
                        && !console_core::is_worktree_workspace_key(k)
                })
            };
            if is_bare_project(self.selected_project_id.as_deref()) {
                console_ui::workspace::ops::close_matching_tabs(&mut self.workspace_root, |t| {
                    matches!(t, WorkspaceTabConfig::Chat { .. })
                });
            }
            for (slot, root) in self.project_workspace_roots.iter_mut() {
                if is_bare_project(slot.as_deref()) {
                    console_ui::workspace::ops::close_matching_tabs(root, |t| {
                        matches!(t, WorkspaceTabConfig::Chat { .. })
                    });
                }
            }
        }

        let current_dead = self
            .selected_project_id
            .as_deref()
            .is_some_and(|key| dead.iter().any(|d| d == key));
        let mut removed_roots: Vec<console_core::WorkspaceNode> = Vec::new();
        for key in &dead {
            let path = self.workspace_path_for_key(key);
            let slot = Some(key.clone());
            if let Some(root) = self.project_workspace_roots.remove(&slot) {
                removed_roots.push(root);
            }
            self.project_active_panes.remove(&slot);
            // Its scripts, run output and live run streams go with it
            // (dropping a stream's task closes its connection).
            self.project_scripts_by_project.remove(key);
            self.project_script_streams
                .retain(|(stream_key, _), _| stream_key != key);
            if let Some(path) = path {
                self.right_sidebar_terminals_by_cwd.remove(&path);
                self.persisted_bottom_terminals.remove(&path);
                self.persisted_script_tabs.remove(&path);
            }
        }

        if current_dead {
            let key = self.selected_project_id.clone().unwrap_or_default();
            removed_roots.push(self.workspace_root.clone());
            let project_slot = Some(console_core::project_id_of_workspace_key(&key).to_owned());
            self.workspace_root = self
                .project_workspace_roots
                .get(&project_slot)
                .cloned()
                .unwrap_or_else(|| {
                    console_core::WorkspaceNode::leaf(console_core::desk_leaf_id(&project_slot))
                });
            self.selected_project_id = project_slot.clone();
            self.restore_active_pane(&project_slot);
        }

        // Any pane still pointing at a dead workspace goes back to its project.
        for state in self.workspace_pane_states.values_mut() {
            if let Some(key) = state.selected_project_id.clone()
                && dead.contains(&key)
            {
                state.selected_project_id =
                    Some(console_core::project_id_of_workspace_key(&key).to_owned());
                state.branches = Rc::from([]);
                state.branch_loaded = false;
                state.branch_cwd = None;
            }
        }

        // Kill terminals only the discarded workspaces used.
        let mut still_used: std::collections::HashSet<String> = std::collections::HashSet::new();
        let terminal_ids = |root: &console_core::WorkspaceNode| -> Vec<String> {
            root.leaves()
                .iter()
                .flat_map(|leaf| leaf.tabs.iter())
                .filter_map(|tab| match tab {
                    WorkspaceTabConfig::Terminal { terminal_id, .. } => Some(terminal_id.clone()),
                    _ => None,
                })
                .collect()
        };
        still_used.extend(terminal_ids(&self.workspace_root));
        for root in self.project_workspace_roots.values() {
            still_used.extend(terminal_ids(root));
        }
        for root in &removed_roots {
            for terminal_id in terminal_ids(root) {
                if !still_used.contains(&terminal_id)
                    && let Some(view) = self.terminals.remove(&terminal_id)
                {
                    view.update(cx, |terminal, _| terminal.kill());
                }
            }
            for leaf in root.leaves() {
                self.workspace_pane_states.remove(&leaf.id);
                self.pending_transcripts.remove(&leaf.id);
                self.browser_annotations.remove(&leaf.id);
            }
        }
        self.sweep_unreferenced_browser_views(cx);
        self.trim_file_caches(cx);
        self.trim_changes_review_files();
        self.sync_workspace_webviews(cx);
        self.persist_layout();
        self.persist_workspaces();
        if current_dead {
            self.refresh_file_tree(cx);
        }
        cx.notify();
    }

    /// Whether any chat tab still sits on a bare project desk. Since the
    /// per-chat switch, live sessions always open into their own desk, so a
    /// chat tab on the project desk is a leftover from an older layout.
    fn has_stale_project_chat_tabs(&self) -> bool {
        let has_chat = |root: &console_core::WorkspaceNode| {
            root.leaves().iter().any(|leaf| {
                leaf.tabs
                    .iter()
                    .any(|t| matches!(t, WorkspaceTabConfig::Chat { .. }))
            })
        };
        // The on-screen root, when the selection is a bare project desk.
        if self.selected_project_id.as_deref().is_some_and(|key| {
            !console_core::is_session_workspace_key(key)
                && !console_core::is_worktree_workspace_key(key)
        }) && has_chat(&self.workspace_root)
        {
            return true;
        }
        self.project_workspace_roots
            .iter()
            .filter(|(slot, _)| {
                slot.as_deref().is_some_and(|key| {
                    !console_core::is_session_workspace_key(key)
                        && !console_core::is_worktree_workspace_key(key)
                })
            })
            .any(|(_, root)| has_chat(root))
    }

    /// Release resources owned by a tab leaving the current tree: terminal
    /// views (dropping the entity cancels its tasks and releases the PTY —
    /// otherwise closed terminals leak shell processes until restart) and
    /// cached file/viewer state for closed file tabs. Terminals in cached
    /// background workspaces are intentionally kept alive.
    fn dispose_closed_tab(&mut self, tab: &WorkspaceTabConfig, cx: &mut Context<Self>) {
        match tab {
            WorkspaceTabConfig::Terminal { terminal_id, .. } => {
                let still_referenced = self
                    .workspace_root
                    .leaves()
                    .iter()
                    .flat_map(|leaf| leaf.tabs.iter())
                    .any(|open_tab| {
                        matches!(
                            open_tab,
                            WorkspaceTabConfig::Terminal {
                                terminal_id: open_id,
                                ..
                            } if open_id == terminal_id
                        )
                    });
                if !still_referenced && let Some(view) = self.terminals.remove(terminal_id) {
                    view.update(cx, |terminal, _| terminal.kill());
                }
            }
            WorkspaceTabConfig::File { path, .. } | WorkspaceTabConfig::Diff { path, .. } => {
                self.evict_file_caches_for_path(path, cx);
            }
            WorkspaceTabConfig::Browser { browser_id, .. } => {
                let still_referenced = self
                    .workspace_root
                    .leaves()
                    .iter()
                    .flat_map(|leaf| leaf.tabs.iter())
                    .any(|open_tab| {
                        matches!(
                            open_tab,
                            WorkspaceTabConfig::Browser {
                                browser_id: open_id,
                                ..
                            } if open_id == browser_id
                        )
                    });
                if !still_referenced && let Some(view) = self.browser_views.remove(browser_id) {
                    view.update(cx, |browser, cx| browser.close(cx));
                }
            }
            WorkspaceTabConfig::Artifact { .. } => {
                // Keyed by the tab's stable id in `browser_views` like a
                // browser tab, so the native webview tears down with it.
                let tab_id = tab.id();
                let still_referenced = self
                    .workspace_root
                    .leaves()
                    .iter()
                    .flat_map(|leaf| leaf.tabs.iter())
                    .any(|open_tab| open_tab.id() == tab_id);
                if !still_referenced && let Some(view) = self.browser_views.remove(&tab_id) {
                    view.update(cx, |browser, cx| browser.close(cx));
                }
            }
            WorkspaceTabConfig::Chat { .. } => {}
            WorkspaceTabConfig::PullRequest { .. } => {
                let tab_id = tab.id();
                let still_referenced = self
                    .workspace_root
                    .leaves()
                    .iter()
                    .flat_map(|leaf| leaf.tabs.iter())
                    .any(|open_tab| open_tab.id() == tab_id);
                if !still_referenced {
                    self.pull_request_views.remove(&tab_id);
                }
            }
            WorkspaceTabConfig::Settings { .. } => {}
            WorkspaceTabConfig::Device { .. } => {
                self.close_unused_server_views(cx);
            }
            WorkspaceTabConfig::Computer { .. } => {
                self.close_unused_server_views(cx);
            }
            WorkspaceTabConfig::AgentBrowser { .. } => {
                self.close_unused_agent_browser_views();
            }
            WorkspaceTabConfig::FileTree { .. } => {
                let tab_id = tab.id();
                let still_referenced = self
                    .workspace_root
                    .leaves()
                    .iter()
                    .flat_map(|leaf| leaf.tabs.iter())
                    .any(|open_tab| open_tab.id() == tab_id);
                if !still_referenced {
                    self.file_tree_data.remove(&tab_id);
                    self.file_tree_expanded.remove(&tab_id);
                    self.file_tree_scrolls.remove(&tab_id);
                }
            }
            WorkspaceTabConfig::ChangesReview { .. } => {
                let tab_id = tab.id();
                let still_referenced = self
                    .workspace_root
                    .leaves()
                    .iter()
                    .flat_map(|leaf| leaf.tabs.iter())
                    .any(|open_tab| open_tab.id() == tab_id);
                if !still_referenced {
                    // Rows and patches are keyed by tab id + selection, so both
                    // need the prefix sweep rather than a single remove.
                    let prefix = format!("{tab_id}|");
                    self.changes_review_data
                        .retain(|key, _| !key.starts_with(&prefix));
                    self.changes_review_diffs
                        .retain(|key, _| !key.starts_with(&prefix));
                    self.changes_review_diff_errors
                        .retain(|key| !key.starts_with(&prefix));
                    self.changes_review_diff_loading
                        .retain(|key| !key.starts_with(&prefix));
                    self.changes_review_expanded.remove(&tab_id);
                    // List state is keyed by tab id + selection too.
                    let list_prefix = format!("changes-review:{tab_id}:");
                    self.viewer_list_states
                        .retain(|key, _| !key.starts_with(&list_prefix));
                }
            }
        }
        // History and the working-tree status are keyed by checkout, not by
        // tab, so they are swept by liveness here rather than in the arm above.
        self.trim_changes_review_commits();
        self.trim_changes_review_files();
    }

    /// Activate a tab in a pane.
    pub fn select_workspace_tab(&mut self, pane_id: &str, tab_id: &str) {
        workspace_ops::select_tab(&mut self.workspace_root, pane_id, tab_id);
        // Refresh the recency timestamp on the freshly-selected tab so the
        // ⌘⇧P palette can sort open tabs by recent activity. Skipped when the
        // tab is unknown (e.g. id collision or stale persisted state).
        if let Some(leaf) = self.workspace_root.leaf_mut(pane_id)
            && let Some(tab) = leaf.tabs.iter_mut().find(|tab| tab.id() == tab_id)
        {
            tab.set_last_active_at_ms(Some(chrono::Utc::now().timestamp_millis()));
        }
        self.active_pane_id = Some(pane_id.to_string());
        self.persist_workspaces();
    }

    /// Activate a tab and sync the pane's content to it: selected session,
    /// project picker, transcript/composer, inspector. Shared by mouse clicks
    /// and the Option+1–9 shortcuts so both switch content, not just the tab
    /// highlight.
    pub fn activate_workspace_tab(&mut self, pane_id: &str, tab_id: &str, cx: &mut Context<Self>) {
        // A chat tab saved in the wrong workspace (e.g. a worktree chat that
        // predates per-worktree workspaces) is moved to its own workspace
        // instead of being shown in this one.
        if let Some(sid) = tab_id.strip_prefix("chat:")
            && let Some(target) = self.target_workspace_for_session(sid)
            && self.selected_project_id.as_deref() != Some(target.as_str())
        {
            self.select_and_open_session(sid.to_string(), cx);
            return;
        }
        let prev_sid = self.active_session_for_pane(pane_id);
        self.select_workspace_tab(pane_id, tab_id);
        self.sync_workspace_webviews(cx);
        if let Some(sid) = tab_id.strip_prefix("chat:") {
            super::macos_notifications::clear_for_session(sid);
            self.selected_session_id = Some(sid.to_string());
            // The pane's workspace key: the project, or project + worktree.
            let key = self
                .sessions_iter()
                .find(|s| s.id == sid)
                .and_then(|session| self.workspace_key_for_header(session));
            if let Some(key) = key
                && let Some(state) = self.workspace_pane_states.get_mut(pane_id)
            {
                state.selected_project_id = Some(key);
            }
            let transcript_has_messages =
                self.transcript_for_pane(pane_id).read(cx).turn_count() > 0;
            let already_loaded = self
                .workspace_pane_states
                .get(pane_id)
                .and_then(|state| state.loaded_session_id.as_deref())
                == Some(sid);
            if transcript_has_messages && (already_loaded || prev_sid.as_deref() == Some(sid)) {
                if prev_sid.as_deref() != Some(sid) {
                    self.restore_draft_for_pane(pane_id, Some(sid), cx);
                }
                self.refresh_file_tree(cx);
                cx.notify();
                return;
            }
            self.sidebar_draft_ids.remove(sid);
            self.restore_draft_for_pane(pane_id, Some(sid), cx);
            // Switching tabs: clear synchronously so the old session's
            // messages never linger while the new session loads. (The
            // close-tab path intentionally keeps the old transcript
            // visible until its load succeeds; here the tab highlight
            // already moved, so stale content reads as lag.)
            if prev_sid.as_deref() != Some(sid) {
                // The outgoing chat's position is lost with its transcript,
                // so it is recorded here — while the anchor is still the one
                // the user left it at.
                if let Some(prev_sid) = prev_sid.as_deref() {
                    self.save_transcript_scroll_position_for_pane(pane_id, prev_sid, cx);
                }
                self.ensure_transcript_for_pane(pane_id, cx)
                    .update(cx, |t, cx| {
                        t.set_turns(Vec::new(), cx);
                        t.clear_session_changes(cx);
                    });
            }
            self.load_session_messages_for_pane(pane_id.to_string(), sid.to_string(), cx);
        } else if let Some(terminal_id) = tab_id.strip_prefix("term:") {
            // Focus terminal content so keyboard input works immediately (deferred)
            self.selected_session_id = None;
            let terminal_id = terminal_id.to_string();
            let entity = cx.entity().downgrade();
            cx.defer(move |cx| {
                if let Some(window) = cx.active_window() {
                    let _ = window.update(cx, |_, window, cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                if let Some(terminal) = this.terminals.get(&terminal_id) {
                                    window.focus(&terminal.read(cx).focus_handle(cx), cx);
                                }
                            });
                        }
                    });
                }
            });
        } else if let Some(browser_id) = tab_id.strip_prefix("browser:") {
            // Focus browser content so keyboard input (⌘L for address bar, etc.) works immediately (deferred)
            self.selected_session_id = None;
            let browser_id = browser_id.to_string();
            let entity = cx.entity().downgrade();
            cx.defer(move |cx| {
                if let Some(window) = cx.active_window() {
                    let _ = window.update(cx, |_, window, cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                if let Some(browser) = this.browser_views.get(&browser_id) {
                                    window.focus(&browser.read(cx).focus_handle(cx), cx);
                                }
                            });
                        }
                    });
                }
            });
        } else {
            self.selected_session_id = None;
        }
        self.refresh_file_tree(cx);
        cx.notify();
    }

    /// Activate the nth tab (0-based) of the active workspace pane, regardless
    /// of tab type (chat, terminal, file, diff). Backs the Option+1–9
    /// shortcuts; a no-op when no pane is active or it has fewer tabs.
    pub fn select_workspace_tab_by_index(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(pane_id) = self.active_pane_id.clone() else {
            return;
        };
        let Some(leaf) = self
            .workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| leaf.id == pane_id)
        else {
            return;
        };
        let Some(tab) = leaf.tabs.get(index) else {
            return;
        };
        let tab_id = tab.id();
        self.activate_workspace_tab(&pane_id, &tab_id, cx);
    }

    pub fn focus_workspace_pane(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        if self
            .workspace_root
            .leaves()
            .into_iter()
            .all(|leaf| leaf.id != pane_id)
        {
            return;
        }
        self.active_pane_id = Some(pane_id.to_string());
        self.selected_session_id = self.active_session_for_pane(pane_id);
        self.sync_workspace_webviews(cx);
        let key = self
            .selected_session_id
            .as_deref()
            .and_then(|session_id| self.sessions_iter().find(|s| s.id == session_id))
            .and_then(|session| self.workspace_key_for_header(session));
        if let Some(key) = key
            && let Some(state) = self.workspace_pane_states.get_mut(pane_id)
        {
            state.selected_project_id = Some(key);
        }
        self.refresh_file_tree(cx);
        cx.notify();
    }

    /// Close a split pane and collapse its parent into the remaining sibling.
    pub fn close_workspace_pane(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let running = self.running_terminal_count(pane_id, cx);
        if running > 0 {
            let detail = if running == 1 {
                "This split has a running terminal. Closing it will stop the shell and any process it is running.".to_string()
            } else {
                format!(
                    "This split has {running} running terminals. Closing it will stop each shell and any process it is running."
                )
            };
            self.confirm_close_running_terminals(pane_id, "", &detail, cx);
            return;
        }
        self.close_workspace_pane_confirmed(pane_id, cx);
    }

    /// Pane close after the terminal guard has been answered. Must not
    /// re-check running terminals or it would prompt again on the confirm.
    pub(crate) fn close_workspace_pane_confirmed(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        // The pane's chat loses its transcript with the pane, so its position
        // is recorded before the pane goes away.
        self.save_pane_scroll_position(pane_id, cx);
        // A pane close takes its tabs with it, so it needs the same guard as
        // closing one dirty file tab.
        let dirty_paths: Vec<String> = self
            .workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| leaf.id == pane_id)
            .map(|leaf| {
                leaf.tabs
                    .iter()
                    .filter_map(|tab| match tab {
                        WorkspaceTabConfig::File { path, .. } => Some(path.clone()),
                        _ => None,
                    })
                    .filter(|path| {
                        self.viewer_editor_views
                            .get(path)
                            .is_some_and(|(_, _, state, _)| state.read(cx).is_dirty())
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !dirty_paths.is_empty() {
            if let Some(tab_id) = self
                .workspace_root
                .leaves()
                .into_iter()
                .find(|leaf| leaf.id == pane_id)
                .and_then(|leaf| {
                    leaf.tabs.iter().find_map(|tab| match tab {
                        WorkspaceTabConfig::File { path, .. } if dirty_paths.contains(path) => {
                            Some(tab.id())
                        }
                        _ => None,
                    })
                })
            {
                self.request_close_tab(pane_id, &tab_id, cx);
            }
            return;
        }
        let removed_tabs: Vec<WorkspaceTabConfig> = self
            .workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| leaf.id == pane_id)
            .map(|leaf| leaf.tabs.clone())
            .unwrap_or_default();
        if !workspace_ops::close_pane(&mut self.workspace_root, pane_id) {
            return;
        }
        for tab in &removed_tabs {
            self.dispose_closed_tab(tab, cx);
        }
        self.trim_file_caches(cx);
        self.carry_staged_comments(pane_id, cx);
        self.workspace_pane_states.remove(pane_id);
        self.pending_transcripts.remove(pane_id);
        if self.active_pane_id.as_deref() == Some(pane_id) {
            let next_pane_id = self.workspace_root.first_leaf().map(|leaf| leaf.id.clone());
            self.active_pane_id = next_pane_id.clone();
            self.selected_session_id = next_pane_id
                .as_deref()
                .and_then(|id| self.active_session_for_pane(id));
            if let Some(next_pane_id) = next_pane_id {
                let transcript = self.transcript_for_pane(&next_pane_id);
                if let Some(session_id) = self.selected_session_id.clone() {
                    self.load_session_messages_for_pane(next_pane_id, session_id, cx);
                } else {
                    transcript.update(cx, |transcript, cx| {
                        transcript.set_turns(Vec::new(), cx);
                    });
                }
            }
        }
        self.persist_workspaces();
        cx.notify();
    }

    /// If a sidebar drag carries a session whose chat tab is already open in
    /// any pane, focus that pane/tab instead of creating a duplicate.
    /// Returns true when the drop was handled this way.
    /// Tab-bar drags are moves of the tab itself, so they are always allowed through.
    fn focus_existing_chat_tab_from_drag(
        &mut self,
        drag: &WorkspaceDrag,
        cx: &mut Context<Self>,
    ) -> bool {
        if drag.source_pane_id.is_some() {
            return false;
        }
        let session_id = match &drag.tab {
            WorkspaceTabConfig::Chat { session_id, .. } => session_id.clone(),
            _ => return false,
        };
        let tab_id = format!("chat:{session_id}");
        let Some(existing_pane_id) = self
            .workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| leaf.tabs.iter().any(|t| t.id() == tab_id))
            .map(|leaf| leaf.id.clone())
        else {
            return false;
        };

        let prev_sid = self.active_session_for_pane(&existing_pane_id);
        workspace_ops::select_tab(&mut self.workspace_root, &existing_pane_id, &tab_id);
        self.active_pane_id = Some(existing_pane_id.clone());
        self.selected_session_id = Some(session_id.clone());
        if prev_sid.as_deref() != Some(session_id.as_str()) {
            self.restore_draft_for_pane(&existing_pane_id, Some(&session_id), cx);
        }
        self.persist_workspaces();
        cx.notify();
        true
    }

    /// A sidebar drag names a session rather than moving a tab. When that
    /// session belongs to another folder, switch workspaces (like clicking it)
    /// instead of dropping a foreign tab into this workspace's split tree.
    /// Returns true when the drop was diverted this way.
    fn divert_foreign_sidebar_drag(
        &mut self,
        drag: &WorkspaceDrag,
        cx: &mut Context<Self>,
    ) -> bool {
        if drag.source_pane_id.is_some() {
            return false;
        }
        let WorkspaceTabConfig::Chat { session_id, .. } = &drag.tab else {
            return false;
        };
        let target_project_id = self.target_workspace_for_session(session_id);
        if target_project_id != self.selected_project_id {
            self.select_and_open_session(session_id.clone(), cx);
            return true;
        }
        false
    }

    /// Move a dragged tab into the existing target pane as a new tab.
    /// The pane filling the workspace, when one is zoomed.
    pub(crate) fn zoomed_pane_id(&self) -> Option<String> {
        workspace_ops::zoomed_leaf(&self.workspace_root, &self.zoomed_panes)
            .map(|leaf| leaf.id.clone())
    }

    /// The panes on screen: just the zoomed one, or all of them. Native
    /// surfaces (browser, device, computer, media) key their visibility off
    /// this, since they paint above GPUI and would show through a zoomed pane.
    pub(crate) fn visible_leaves(&self) -> Vec<&console_core::LeafPaneNode> {
        match self.zoomed_pane_id() {
            Some(id) => self
                .workspace_root
                .leaves()
                .into_iter()
                .filter(|leaf| leaf.id == id)
                .collect(),
            None => self.workspace_root.leaves(),
        }
    }

    /// Bring the other panes back. Anything that opens or moves a tab into a
    /// pane calls this first, so the new tab never lands in a hidden pane.
    pub(crate) fn unzoom_workspace(&mut self) {
        if self.zoomed_panes.is_empty() {
            return;
        }
        let ids: Vec<String> = self
            .workspace_root
            .leaves()
            .iter()
            .map(|leaf| leaf.id.clone())
            .collect();
        self.zoomed_panes.retain(|id| !ids.contains(id));
    }

    /// Zoom `pane_id` to fill the workspace, or restore the layout if it is
    /// already zoomed.
    pub fn toggle_pane_zoom(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let was_zoomed = self.zoomed_pane_id().as_deref() == Some(pane_id);
        self.unzoom_workspace();
        if !was_zoomed && self.workspace_root.leaves().len() > 1 {
            self.zoomed_panes.insert(pane_id.to_string());
        }
        self.focus_workspace_pane(pane_id, cx);
        self.sync_workspace_webviews(cx);
        cx.notify();
    }

    /// A pane a tab was just moved out of, left with no tabs, is closed so its
    /// sibling takes the space instead of an empty pane staying behind.
    /// Returns whether the pane was removed. The last pane is never removed.
    fn collapse_emptied_source_pane(
        &mut self,
        source_pane_id: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let emptied = self
            .workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| leaf.id == source_pane_id)
            .is_some_and(|leaf| leaf.tabs.is_empty());
        if !emptied || !workspace_ops::close_pane(&mut self.workspace_root, source_pane_id) {
            return false;
        }
        self.carry_staged_comments(source_pane_id, cx);
        self.workspace_pane_states.remove(source_pane_id);
        true
    }

    pub fn move_workspace_tab_to_pane(
        &mut self,
        target_pane_id: String,
        drag: WorkspaceDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.divert_foreign_sidebar_drag(&drag, cx) {
            return;
        }
        if self.focus_existing_chat_tab_from_drag(&drag, cx) {
            return;
        }
        self.unzoom_workspace();
        let source_pane_id = drag.source_pane_id.clone();
        let tab = drag.tab.clone();
        // The chat leaving the source pane and the chat the target pane is
        // about to show both lose their transcript in this move, so both
        // positions are recorded first, while their anchors are still live.
        if let Some(source_pane_id) = source_pane_id.as_deref() {
            self.save_pane_scroll_position(source_pane_id, cx);
        }
        self.save_pane_scroll_position(&target_pane_id, cx);
        let Some(target_pane_id) = workspace_ops::move_tab_to_pane(
            &mut self.workspace_root,
            source_pane_id.clone().as_deref(),
            &target_pane_id,
            drag.tab,
        ) else {
            return;
        };

        if source_pane_id.as_deref() != Some(target_pane_id.as_str())
            && let Some(source_pane_id) = source_pane_id
            && !self.collapse_emptied_source_pane(&source_pane_id, cx)
        {
            if let Some(source_session_id) = self.active_session_for_pane(&source_pane_id) {
                let source_transcript = self.transcript_for_pane(&source_pane_id);
                source_transcript.update(cx, |transcript, cx| {
                    transcript.set_turns(Vec::new(), cx);
                });
                self.load_session_messages_for_pane(source_pane_id, source_session_id, cx);
            } else if self
                .workspace_root
                .leaves()
                .iter()
                .any(|leaf| leaf.id == source_pane_id)
            {
                self.transcript_for_pane(&source_pane_id)
                    .update(cx, |transcript, cx| {
                        transcript.set_turns(Vec::new(), cx);
                    });
            }
        }

        self.active_pane_id = Some(target_pane_id.clone());
        self.ensure_workspace_pane_state(&target_pane_id, window, cx);
        if let WorkspaceTabConfig::Chat { session_id, .. } = tab {
            self.selected_session_id = Some(session_id.clone());
            self.restore_draft_for_pane(&target_pane_id, Some(&session_id), cx);
            self.transcript_for_pane(&target_pane_id)
                .update(cx, |transcript, cx| {
                    transcript.set_turns(Vec::new(), cx);
                });
            self.load_session_messages_for_pane(target_pane_id, session_id, cx);
        }
        self.sync_workspace_webviews(cx);
        self.persist_workspaces();
        cx.notify();
    }

    /// Move a dragged tab into a new split adjacent to the target pane.
    /// `insert_first` puts the dragged tab's pane before the target pane
    /// (left for horizontal, above for vertical splits).
    pub fn move_workspace_tab_to_split(
        &mut self,
        target_pane_id: String,
        drag: WorkspaceDrag,
        direction: console_core::SplitDirection,
        insert_first: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.divert_foreign_sidebar_drag(&drag, cx) {
            return;
        }
        if self.focus_existing_chat_tab_from_drag(&drag, cx) {
            return;
        }
        self.unzoom_workspace();
        let source_pane_id = drag.source_pane_id.clone();
        let tab = drag.tab.clone();
        // The chat leaving the source pane loses its transcript in this move,
        // so its position is recorded first, while the anchor is still live.
        if let Some(source_pane_id) = source_pane_id.as_deref() {
            self.save_pane_scroll_position(source_pane_id, cx);
        }
        let Some(new_pane_id) = workspace_ops::move_tab_to_split(
            &mut self.workspace_root,
            source_pane_id.as_deref(),
            &target_pane_id,
            drag.tab,
            direction,
            insert_first,
        ) else {
            return;
        };

        if let Some(source_pane_id) = source_pane_id
            && !self.collapse_emptied_source_pane(&source_pane_id, cx)
        {
            if let Some(source_session_id) = self.active_session_for_pane(&source_pane_id) {
                let source_transcript = self.transcript_for_pane(&source_pane_id);
                source_transcript.update(cx, |transcript, cx| {
                    transcript.set_turns(Vec::new(), cx);
                });
                self.load_session_messages_for_pane(source_pane_id, source_session_id, cx);
            } else if self
                .workspace_root
                .leaves()
                .iter()
                .any(|leaf| leaf.id == source_pane_id)
            {
                self.transcript_for_pane(&source_pane_id)
                    .update(cx, |transcript, cx| {
                        transcript.set_turns(Vec::new(), cx);
                    });
            }
        }

        self.ensure_workspace_pane_state(&new_pane_id, window, cx);
        self.active_pane_id = Some(new_pane_id.clone());
        if let WorkspaceTabConfig::Chat { session_id, .. } = tab {
            self.selected_session_id = Some(session_id.clone());
            self.sidebar_draft_ids.remove(&session_id);
            self.restore_draft_for_pane(&new_pane_id, Some(&session_id), cx);
            self.transcript_for_pane(&new_pane_id)
                .update(cx, |transcript, cx| {
                    transcript.set_turns(Vec::new(), cx);
                });
            self.load_session_messages_for_pane(new_pane_id, session_id, cx);
        }
        self.sync_workspace_webviews(cx);
        self.persist_workspaces();
        cx.notify();
    }

    /// Locate the pane currently hosting the active chat tab, if one is open.
    pub fn active_chat_pane_ref(&self) -> Option<&str> {
        let session_id = self.selected_session_id.as_deref()?;
        for leaf in self.workspace_root.leaves() {
            if leaf.tabs.iter().any(|t| match t {
                WorkspaceTabConfig::Chat { session_id: s, .. } => s == session_id,
                _ => false,
            }) {
                return Some(&leaf.id);
            }
        }
        None
    }

    /// The chat this workspace's composer state belongs to, as
    /// `(pane_id, session_id)`: the selected chat, or — while a terminal,
    /// file, or browser tab is in front — the workspace's only chat. Staged
    /// file comments, browser annotations, and the sidebar highlight all
    /// follow it.
    ///
    /// Distinct from [`Self::active_chat_pane_id`], which answers "is a chat
    /// actually selected". Opening a subtab or falling back after a pane
    /// close must not be redirected to a chat that is not in front.
    pub(crate) fn focused_chat(&self) -> Option<(&str, &str)> {
        if let Some(pane_id) = self.active_chat_pane_ref() {
            return self
                .selected_session_id
                .as_deref()
                .map(|sid| (pane_id, sid));
        }
        self.workspace_chat()
    }

    /// The chat that owns the current workspace, as `(pane_id, session_id)`,
    /// whichever pane has focus. A workspace is created for one chat, so this
    /// is that chat's tab; if a desk ever holds several (worktree desks can),
    /// the most recently used wins. `None` when no pane holds a chat tab.
    pub(crate) fn workspace_chat(&self) -> Option<(&str, &str)> {
        let mut best: Option<(i64, &str, &str)> = None;
        for leaf in self.workspace_root.leaves() {
            for tab in &leaf.tabs {
                if let WorkspaceTabConfig::Chat {
                    session_id,
                    last_active_at_ms,
                    ..
                } = tab
                {
                    let ts = last_active_at_ms.unwrap_or(0);
                    if best.is_none_or(|(b, _, _)| ts > b) {
                        best = Some((ts, leaf.id.as_str(), session_id.as_str()));
                    }
                }
            }
        }
        best.map(|(_, pane, session)| (pane, session))
    }

    /// Target pane for secondary subtabs (Files, Diffs, Terminals, Browsers).
    /// If a chat is open, opens or targets the right-hand split so the chat stays pinned left.
    pub fn target_subtab_pane_id(&mut self) -> String {
        self.unzoom_workspace();
        let chat_pane_id = self.workspace_chat().map(|(pane, _)| pane.to_owned());
        if let Some(chat_pane_id) = chat_pane_id {
            let other_pane = self
                .workspace_root
                .leaves()
                .into_iter()
                .find(|l| l.id != chat_pane_id)
                .map(|l| l.id.clone());

            if let Some(other_id) = other_pane {
                other_id
            } else if let Some(new_id) = console_ui::workspace::ops::split_pane(
                &mut self.workspace_root,
                &chat_pane_id,
                console_core::SplitDirection::Horizontal,
            ) {
                // Only a split made by opening a tab animates in; switching
                // workspaces, returning from settings and dragging do not.
                self.new_split_pane = Some(new_id.clone());
                new_id
            } else {
                chat_pane_id
            }
        } else {
            self.active_pane_id
                .clone()
                .unwrap_or_else(|| "pane-main".to_string())
        }
    }
}
