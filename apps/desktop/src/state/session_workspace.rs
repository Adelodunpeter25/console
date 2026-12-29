//! Which project and workspace a chat belongs to, and switching to it.

use std::rc::Rc;

use console_core::{ProjectInfo, SessionHeader};
use gpui::Context;

use super::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// Point a pane's project picker at the project a loaded session belongs
    /// to, so opening a chat never shows a stale "No project".
    pub(super) fn sync_project_from_session_for_pane(
        &mut self,
        pane_id: &str,
        header: &SessionHeader,
        cx: &mut Context<Self>,
    ) {
        // A pending user pick beats a possibly stale server header (e.g. a
        // just-cleared No project whose update hasn't landed): apply it and
        // skip header resolution plus the branch fetch.
        if let Some(override_project) = self.pending_project_override.get(&header.id).cloned() {
            if override_project != self.pane_workspace_key(pane_id) {
                if let Some(state) = self.workspace_pane_states.get_mut(pane_id) {
                    state.selected_project_id = override_project.clone();
                    state.branches = Rc::from([]);
                    state.branch_loaded = true;
                    state.branch_is_git_repository = false;
                }
                self.selected_project_id = override_project;
                cx.notify();
            }
            return;
        }
        let resolved: Option<ProjectInfo> = self
            .projects_iter()
            .find(|project| project.path == header.cwd)
            .or_else(|| {
                header
                    .project_id
                    .as_deref()
                    .and_then(|id| self.projects_iter().find(|project| project.id == id))
            })
            .cloned();
        let target_id = resolved.as_ref().map(|project| {
            self.qualify_desk_key(
                &header.id,
                match console_core::session_checkout_path(
                    &console_core::types::session::session_list_item_from_header(header),
                    Some(&project.path),
                ) {
                    Some(path) => console_core::worktree_workspace_key(&project.id, path),
                    None => console_core::session_workspace_key(&project.id, &header.id),
                },
            )
        });
        // Same project (worktree or not): the pane's workspace already fits
        // this chat. Switching workspaces is `switch_workspace_for_session`'s
        // job, never a side effect of applying a header.
        let same_project = |a: &Option<String>, b: &Option<String>| match (a, b) {
            (Some(a), Some(b)) => {
                console_core::project_id_of_workspace_key(a)
                    == console_core::project_id_of_workspace_key(b)
            }
            (None, None) => true,
            _ => false,
        };
        if same_project(&target_id, &self.pane_workspace_key(pane_id)) {
            return;
        }
        if let Some(state) = self.workspace_pane_states.get_mut(pane_id) {
            state.selected_project_id = target_id.clone();
            state.branches = Rc::from([]);
            state.branch_loaded = resolved.is_none();
            state.branch_is_git_repository = false;
        }
        self.selected_project_id = target_id;
        let Some(project) = resolved else {
            cx.notify();
            return;
        };

        self.reload_branches_for_pane(pane_id.to_string(), project.path, cx);
        cx.notify();
    }

    /// Resolve the project a session belongs to: its stored project id first,
    /// then a cwd path match. Shared by sidebar opens and sidebar drops so a
    /// foreign session always switches workspaces instead of mixing folders.
    pub(crate) fn target_project_for_session(&self, session_id: &str) -> Option<ProjectInfo> {
        // A pending user pick beats a possibly stale server header. `None`
        // (cleared to No project) resolves to no project immediately.
        if let Some(override_project) = self.pending_project_override.get(session_id) {
            let pid = override_project.as_ref()?;
            if let Some(p) = self.projects_iter().find(|p| &p.id == pid) {
                return Some(p.clone());
            }
            // Project gone (deleted?): fall through to normal order.
        }
        let target_session = self.sessions_iter().find(|s| s.id == session_id)?;
        if let Some(pid) = &target_session.project_id
            && let Some(p) = self.projects_iter().find(|p| &p.id == pid)
        {
            return Some(p.clone());
        }
        self.projects_iter()
            .find(|p| !target_session.cwd.is_empty() && p.path == target_session.cwd)
            .cloned()
    }

    /// The workspace key a session opens in: its worktree's workspace when it
    /// runs in one, else its own chat workspace. A project the user just
    /// picked in the footer wins (and means the project's own folder), like it
    /// does for `target_project_for_session`.
    pub(crate) fn target_workspace_for_session(&self, session_id: &str) -> Option<String> {
        let project = self.target_project_for_session(session_id)?;
        let session = self.sessions_iter().find(|s| s.id == session_id)?;
        // One chat, one desk: even a footer-project override opens the chat
        // into its own workspace rooted at the picked project's folder.
        Some(self.qualify_desk_key(
            session_id,
            match console_core::session_checkout_path(session, Some(&project.path)) {
                Some(path) => console_core::worktree_workspace_key(&project.id, path),
                None => console_core::session_workspace_key(&project.id, session_id),
            },
        ))
    }

    /// Reconcile a folder-change confirmation from the server: adopt the
    /// returned header as truth, and retire the pending override when the
    /// header matches the user's pick (a newer pick keeps its own entry).
    /// Only touches in-memory state on match — a stale response must never
    /// regress a newer user intent.
    pub(crate) fn confirm_project_override(&mut self, session_id: &str, header: &SessionHeader) {
        let satisfied = self
            .pending_project_override
            .get(session_id)
            .is_some_and(|ov| ov.as_deref() == header.project_id.as_deref());
        if !satisfied {
            return;
        }
        self.pending_project_override.remove(session_id);
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.project_id = header.project_id.clone();
                session.cwd = header.cwd.clone();
            }
        });
    }

    /// Remember which pane holds focus for the current workspace, so splits
    /// keep their focus across workspace switches.
    pub(crate) fn remember_active_pane(&mut self) {
        if let Some(pane_id) = self.active_pane_id.clone() {
            self.project_active_panes
                .insert(self.selected_project_id.clone(), pane_id);
        }
    }

    /// Pane to focus now that `workspace_root` holds `project_id`'s tree: that
    /// workspace's remembered pane when still present, else the current pane
    /// when present, else the first leaf.
    pub(crate) fn restore_active_pane(&mut self, project_id: &Option<String>) {
        let remembered = self
            .project_active_panes
            .get(project_id)
            .cloned()
            .filter(|id| {
                self.workspace_root
                    .leaves()
                    .iter()
                    .any(|leaf| &leaf.id == id)
            });
        let current = self.active_pane_id.clone().filter(|id| {
            self.workspace_root
                .leaves()
                .iter()
                .any(|leaf| &leaf.id == id)
        });
        let first = self.workspace_root.first_leaf().map(|leaf| leaf.id.clone());
        self.active_pane_id = remembered.or(current).or(first);
    }

    /// Put the app in the workspace `id`'s chat belongs to — its project's, or
    /// its worktree's — stashing the workspace it leaves and restoring (or
    /// creating) the target. Returns whether the workspace changed. Does not
    /// open the chat tab or load messages; callers do that themselves.
    pub(crate) fn switch_workspace_for_session(
        &mut self,
        id: &str,
        active_pane_id: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let target_session = self.sessions_iter().find(|s| s.id == id).cloned();
        let target_project = self.target_project_for_session(id);
        // The workspace key: the project id, or project + worktree path.
        let target_project_id = self.target_workspace_for_session(id);
        // The desk we're leaving goes cached with its live transcript entity,
        // but the persisted scroll map is only as fresh as the last snapshot —
        // record the outgoing chat's position before the tree swap.
        self.save_pane_scroll_position(active_pane_id, cx);

        // A workspace switch occurs if target_project_id differs from current project,
        // or if switching from an unassociated workspace into a project when tabs are already open.
        let is_different_project = match (&self.selected_project_id, &target_project_id) {
            (Some(current), Some(target)) => current != target,
            (Some(_), None) => true,
            (None, Some(target)) => {
                self.workspace_root
                    .leaves()
                    .iter()
                    .any(|l| !l.tabs.is_empty())
                    // A parked workspace comes back whole, even from an empty desk.
                    || self
                        .project_workspace_roots
                        .get(&Some(target.clone()))
                        .is_some_and(|root| !console_ui::workspace::ops::is_workspace_empty(root))
            }
            (None, None) => false,
        };

        let tab_id = format!("chat:{id}");
        if is_different_project {
            // A chat lives in exactly one workspace: drop stale copies from
            // the current tree before stashing so the old folder doesn't keep
            // the moved tab, and from every other cached workspace.
            console_ui::workspace::ops::close_matching_tabs(&mut self.workspace_root, |t| {
                t.id() == tab_id
            });
            for (key, root) in self.project_workspace_roots.iter_mut() {
                if key != &target_project_id {
                    console_ui::workspace::ops::close_matching_tabs(root, |t| t.id() == tab_id);
                }
            }
            // Remember this workspace's focused pane before leaving it.
            self.remember_active_pane();
            // Park the desk whole under its key and load the target desk.
            let outgoing_key = self.selected_project_id.clone();
            self.workspace_root = console_ui::workspace::ops::switch_desk(
                &mut self.project_workspace_roots,
                &self.workspace_root,
                &outgoing_key,
                &target_project_id,
            );
            self.selected_project_id = target_project_id.clone();
            if let Some(state) = self.workspace_pane_states.get_mut(active_pane_id) {
                state.selected_project_id = target_project_id.clone();
                state.branches = Rc::from([]);
                state.branch_loaded = target_project.is_none();
                state.branch_is_git_repository = false;
            }

            // Restore previously opened tabs for this project, or start a clean leaf
            // (a desk that has never been visited starts with a pane of its own).
            // Back on this workspace's remembered split focus before opening.
            self.restore_active_pane(&target_project_id);
            // Heal legacy mixed saves and keep any existing copy's folder in step.
            console_ui::workspace::ops::retain_project_tabs(
                &mut self.workspace_root,
                &target_project_id,
            );
            console_ui::workspace::ops::set_tab_project(
                &mut self.workspace_root,
                &tab_id,
                target_project_id.clone(),
            );

            // Refresh git branch info for the new project — against the
            // session's own folder, which for a worktree chat is its worktree.
            if let Some(project) = &target_project {
                let cwd = target_session
                    .as_ref()
                    .map(|s| s.cwd.clone())
                    .filter(|cwd| !cwd.is_empty())
                    .unwrap_or_else(|| project.path.clone());
                self.reload_branches_for_pane(active_pane_id.to_string(), cwd, cx);
            }
            self.persist_layout();
            self.persist_workspaces();
            // The swapped-out tree may have had the visible browser tab; the
            // new tree's webview set is entirely different, so re-sync
            // visibility or the old browser keeps painting above everything.
            self.sync_workspace_webviews(cx);
        } else if self.selected_project_id.is_none() && target_project_id.is_some() {
            self.selected_project_id = target_project_id.clone();
            if let Some(state) = self.workspace_pane_states.get_mut(active_pane_id) {
                state.selected_project_id = target_project_id.clone();
            }
            self.persist_layout();
            self.persist_workspaces();
        } else {
            // Same workspace: drop foreign tabs and keep the reopened tab's
            // folder in step so close/reopen can't strand it in the wrong place.
            console_ui::workspace::ops::retain_project_tabs(
                &mut self.workspace_root,
                &self.selected_project_id,
            );
            console_ui::workspace::ops::set_tab_project(
                &mut self.workspace_root,
                &tab_id,
                target_project_id.clone(),
            );
            // A reopened No-project chat must not inherit a drifted pane
            // project: pin pane + global to explicit None and persist.
            if target_project_id.is_none() {
                let mut changed = false;
                if self.pane_workspace_key(active_pane_id).is_some() {
                    if let Some(state) = self.workspace_pane_states.get_mut(active_pane_id) {
                        state.selected_project_id = None;
                        state.branches = Rc::from([]);
                        state.branch_loaded = true;
                        state.branch_is_git_repository = false;
                    }
                    changed = true;
                }
                if self.selected_project_id.is_some() {
                    self.selected_project_id = None;
                    changed = true;
                }
                if changed {
                    self.persist_layout();
                    self.persist_workspaces();
                }
            }
        }

        is_different_project
    }
}
