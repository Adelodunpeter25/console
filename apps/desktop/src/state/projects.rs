//! Project and branch selection: the footer pickers, the native folder
//! picker for adding a project, and Git branch checkout.

use std::rc::Rc;

use console_core::{CreateSessionDto, CreateWorktreeSpec, ProjectInfo, UpdateSessionDto};
use gpui::Context;

use super::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// The project behind a pane's workspace. In a worktree workspace the
    /// returned `path` is the worktree's folder, not the project's main
    /// checkout, so everything that reads it — terminals, file tree, search,
    /// quick open, new chats — follows the checkout the workspace is for.
    pub(crate) fn selected_project_for_pane(&self, pane_id: &str) -> Option<ProjectInfo> {
        let key = self.pane_workspace_key(pane_id)?;
        let (project_id, worktree) = console_core::split_workspace_key(&key);
        let mut project = self.projects_iter().find(|p| p.id == project_id)?.clone();
        if let Some(path) = worktree {
            project.path = path.to_owned();
        }
        Some(project)
    }

    /// The real project id behind a pane's workspace key. Server calls and
    /// project lookups need this; the workspace key itself also encodes which
    /// worktree the pane is in.
    pub(crate) fn pane_real_project_id(&self, pane_id: &str) -> Option<String> {
        self.pane_workspace_key(pane_id)
            .map(|key| console_core::project_id_of_workspace_key(&key).to_owned())
    }

    /// The folder a workspace key stands for: the worktree path, or the
    /// project's registered folder.
    pub(crate) fn workspace_path_for_key(&self, key: &str) -> Option<String> {
        match console_core::split_workspace_key(key) {
            (_, Some(path)) => Some(path.to_owned()),
            (project_id, None) => self.projects_iter()
                .find(|p| p.id == project_id)
                .map(|p| p.path.clone()),
        }
    }

    /// The workspace a session's tabs live in: its worktree's workspace when
    /// it runs outside the project folder, else the chat's own desk. Falls
    /// back to what the header alone says while projects are still loading.
    pub(crate) fn workspace_key_for_header(
        &self,
        session: &console_core::SessionHeader,
    ) -> Option<String> {
        let project = session
            .project_id
            .as_deref()
            .and_then(|id| self.projects_iter().find(|p| p.id == id))
            .or_else(|| {
                (!session.cwd.is_empty())
                    .then(|| self.projects_iter().find(|p| p.path == session.cwd))
                    .flatten()
            });
        match project {
            Some(project) => Some(self.qualify_desk_key(
                &session.id,
                match console_core::session_checkout_path(session, Some(&project.path)) {
                    Some(path) => console_core::worktree_workspace_key(&project.id, path),
                    // One chat, one desk: plain chats each get their own
                    // workspace too.
                    None => console_core::session_workspace_key(&project.id, &session.id),
                },
            )),
            None => console_core::workspace_key_for_session(session, None)
                .map(|key| self.qualify_desk_key(&session.id, key)),
        }
    }

    pub fn select_project_for_pane(
        &mut self,
        pane_id: String,
        project_id: String,
        cx: &mut Context<Self>,
    ) {
        let project_id_for_client = project_id.clone();
        // Lock the working directory once a chat has messages. Each run
        // reloads header.cwd for prompt-ref expansion, project context, and
        // all tool paths — changing it mid-chat mixes old context with a
        // new project.
        if self.session_has_messages(&pane_id) {
            return;
        }
        let old_workspace_id = self.selected_project_id.clone();
        let new_workspace_id = Some(project_id.clone());
        let session_id = self.active_session_for_pane(&pane_id);
        // Remember the user's pick until the server confirms it, so a fast
        // close + reopen can't resurrect the stale header project.
        if let Some(ref sid) = session_id {
            self.pending_project_override
                .insert(sid.clone(), Some(project_id.clone()));
        }
        let active_tab_id = self
            .workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| leaf.id == pane_id)
            .and_then(|leaf| leaf.active_tab_id.clone());

        if old_workspace_id != new_workspace_id {
            // Move the pane's active tab into the new folder's workspace so a
            // workspace never holds tabs from another folder. Immediate switch
            // to the new workspace keeps the moved chat visible.
            let mut moved_tab = active_tab_id.and_then(|tid| {
                console_ui::workspace::ops::take_tab(&mut self.workspace_root, &tid)
            });
            if let Some(tab) = moved_tab.as_mut() {
                tab.set_project_id(new_workspace_id.clone());
            }
            // Remember this workspace's focused pane before leaving it.
            self.remember_active_pane();
            // Stash the remaining (old-folder) tabs under the old workspace.
            self.project_workspace_roots
                .insert(old_workspace_id, self.workspace_root.clone());
            // Load the target workspace, starting from a fresh leaf when unseen.
            let mut target_root = self
                .project_workspace_roots
                .get(&new_workspace_id)
                .cloned()
                .unwrap_or_else(|| {
                    console_core::WorkspaceNode::leaf(console_core::desk_leaf_id(&new_workspace_id))
                });
            // Drop any stale tabs from other folders (heals legacy mixed saves).
            console_ui::workspace::ops::retain_project_tabs(&mut target_root, &new_workspace_id);
            let target_pane_id = target_root
                .leaves()
                .iter()
                .find(|leaf| leaf.id == pane_id)
                .map(|leaf| leaf.id.clone())
                .or_else(|| target_root.first_leaf().map(|leaf| leaf.id.clone()))
                .unwrap_or_else(|| pane_id.clone());
            if let Some(tab) = moved_tab {
                console_ui::workspace::ops::open_tab(&mut target_root, &target_pane_id, tab);
            }
            // Remember the target root for future switches before swapping in.
            self.project_workspace_roots
                .insert(new_workspace_id.clone(), target_root.clone());
            self.workspace_root = target_root;
            self.active_pane_id = Some(target_pane_id.clone());
            // The moved tab is the visible focus of the new workspace.
            self.project_active_panes
                .insert(new_workspace_id.clone(), target_pane_id.clone());
            if let Some(state) = self.workspace_pane_states.get_mut(&pane_id) {
                state.selected_project_id = new_workspace_id.clone();
                state.branches = Rc::from([]);
                state.branch_loaded = false;
                state.branch_is_git_repository = false;
            }
            if let Some(state) = self.workspace_pane_states.get_mut(&target_pane_id) {
                state.selected_project_id = new_workspace_id.clone();
                state.branches = Rc::from([]);
                state.branch_loaded = false;
                state.branch_is_git_repository = false;
            }
            self.selected_project_id = new_workspace_id.clone();
            // The old tree (with its browser tabs) just went into the stash,
            // so its webviews must be hidden now: the native view paints
            // above everything until a sync marks it inactive.
            self.sync_workspace_webviews(cx);
            self.persist_layout();
            self.persist_workspaces();
        } else {
            if let Some(state) = self.workspace_pane_states.get_mut(&pane_id) {
                state.selected_project_id = Some(project_id.clone());
                state.branches = Rc::from([]);
                state.branch_loaded = false;
                state.branch_is_git_repository = false;
            }
            self.selected_project_id = Some(project_id);
            // Same-folder change: keep the tab's stored project in step.
            if let Some(tid) = active_tab_id {
                console_ui::workspace::ops::set_tab_project(
                    &mut self.workspace_root,
                    &tid,
                    new_workspace_id,
                );
            }
            self.persist_workspaces();
        }
        cx.notify();

        let effective_pane = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| pane_id.clone());
        let Some(project) = self.selected_project_for_pane(&effective_pane) else {
            return;
        };

        // Point the active session at this project so the sidebar reflects the
        // change immediately; persist the cwd change on the backend.
        // Use the pre-move session id: after the workspace switch the old
        // pane id may no longer exist in the active tree.
        if let Some(sid) = session_id.clone() {
            self.update_sessions(|sessions| {
                if let Some(session) = sessions.iter_mut().find(|s| s.id == sid) {
                    session.project_id = Some(project.id.clone());
                    session.cwd = project.path.clone();
                }
            });
        }

        let path = project.path.clone();
        self.transcript_for_pane(&effective_pane)
            .update(cx, |transcript, _| {
                transcript.set_session_cwd(Some(path.clone()));
            });
        self.refresh_file_tree(cx);

        let client = self.client_for_project(&project_id_for_client);
        let entity = cx.entity().downgrade();
        let pane_id_for_result = effective_pane;
        let project_id_for_dto = project.id;
        cx.spawn(async move |_entity, cx| {
            if let Some(session_id) = session_id {
                match client
                    .sessions
                    .update(
                        &session_id,
                        UpdateSessionDto {
                            title: None,
                            cwd: Some(path.clone()),
                            project_id: Some(Some(project_id_for_dto)),
                            model_id: None,
                            provider: None,
                            approval_mode: None,
                            thinking_level: None,
                            pinned: None,
                        },
                    )
                    .await
                {
                    Ok(header) => {
                        let sid = session_id.clone();
                        cx.update(|cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, _| {
                                    this.confirm_project_override(&sid, &header)
                                });
                            }
                        });
                    }
                    Err(error) => {
                        let message = format!("Unable to update session workspace: {error}");
                        cx.update(|cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, cx| {
                                    this.pending_project_override.remove(&session_id);
                                    this.set_error(message, cx)
                                });
                            }
                        });
                    }
                }
            }

            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.reload_branches_for_pane(pane_id_for_result, path, cx)
                    });
                }
            });
        })
        .detach();
    }

    /// Drop the project selection: new sessions use the server's sandboxed
    /// scratch directory with no project scope. The server owns that path
    /// (its storage layout), so the client only clears the link and adopts
    /// the confirmed header's cwd.
    pub fn clear_project_for_pane(&mut self, pane_id: String, cx: &mut Context<Self>) {
        // Same lock as select_project_for_pane — clearing the project
        // changes cwd, which is unsafe once a chat has messages.
        if self.session_has_messages(&pane_id) {
            return;
        }
        let old_workspace_id = self.selected_project_id.clone();
        let new_workspace_id: Option<String> = None;
        let pre_move_session = self.active_session_for_pane(&pane_id);
        let active_tab_id = self
            .workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| leaf.id == pane_id)
            .and_then(|leaf| leaf.active_tab_id.clone());

        if old_workspace_id != new_workspace_id {
            let mut moved_tab = active_tab_id.and_then(|tid| {
                console_ui::workspace::ops::take_tab(&mut self.workspace_root, &tid)
            });
            if let Some(tab) = moved_tab.as_mut() {
                tab.set_project_id(None);
            }
            // Remember this workspace's focused pane before leaving it.
            self.remember_active_pane();
            self.project_workspace_roots
                .insert(old_workspace_id, self.workspace_root.clone());
            let mut target_root = self
                .project_workspace_roots
                .get(&new_workspace_id)
                .cloned()
                .unwrap_or_else(|| {
                    console_core::WorkspaceNode::leaf(console_core::desk_leaf_id(&new_workspace_id))
                });
            console_ui::workspace::ops::retain_project_tabs(&mut target_root, &new_workspace_id);
            let target_pane_id = target_root
                .leaves()
                .iter()
                .find(|leaf| leaf.id == pane_id)
                .map(|leaf| leaf.id.clone())
                .or_else(|| target_root.first_leaf().map(|leaf| leaf.id.clone()))
                .unwrap_or_else(|| pane_id.clone());
            if let Some(tab) = moved_tab {
                console_ui::workspace::ops::open_tab(&mut target_root, &target_pane_id, tab);
            }
            self.project_workspace_roots
                .insert(new_workspace_id.clone(), target_root.clone());
            self.workspace_root = target_root;
            self.active_pane_id = Some(target_pane_id.clone());
            // The moved tab is the visible focus of the new workspace.
            self.project_active_panes
                .insert(new_workspace_id.clone(), target_pane_id.clone());
            if let Some(state) = self.workspace_pane_states.get_mut(&pane_id) {
                state.selected_project_id = None;
                state.branches = Rc::from([]);
                state.branch_loaded = true;
                state.branch_is_git_repository = false;
            }
            if let Some(state) = self.workspace_pane_states.get_mut(&target_pane_id) {
                state.selected_project_id = None;
                state.branches = Rc::from([]);
                state.branch_loaded = true;
                state.branch_is_git_repository = false;
            }
            self.selected_project_id = None;
            self.persist_layout();
            self.persist_workspaces();
        } else {
            if let Some(state) = self.workspace_pane_states.get_mut(&pane_id) {
                state.selected_project_id = None;
                state.branches = Rc::from([]);
                state.branch_loaded = true;
                state.branch_is_git_repository = false;
            }
            if let Some(tid) = active_tab_id {
                console_ui::workspace::ops::set_tab_project(&mut self.workspace_root, &tid, None);
            }
            self.persist_workspaces();
        }
        cx.notify();

        let effective_pane = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| pane_id.clone());
        let Some(session_id) = pre_move_session else {
            return;
        };
        // Remember the clear until the server confirms, like select above.
        self.pending_project_override
            .insert(session_id.clone(), None);

        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|s| s.id == session_id) {
                session.project_id = None;
            }
        });
        self.refresh_file_tree(cx);

        let client = self.client_for_pane(&pane_id);
        let entity = cx.entity().downgrade();
        let pane_for_confirm = effective_pane;
        cx.spawn(async move |_entity, cx| {
            match client
                .sessions
                .update(
                    &session_id,
                    UpdateSessionDto {
                        title: None,
                        // No cwd: the server derives its own sandboxed scratch
                        // dir (its storage layout, which a client-side guess
                        // cannot know — e.g. a remote host). The confirmed
                        // header below carries the real path back.
                        cwd: None,
                        // Explicit null: omitting the key would let the server
                        // re-infer a project from the cwd.
                        project_id: Some(None),
                        model_id: None,
                        provider: None,
                        approval_mode: None,
                        thinking_level: None,
                        pinned: None,
                    },
                )
                .await
            {
                Ok(header) => {
                    let sid = session_id.clone();
                    let cwd = header.cwd.clone();
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.confirm_project_override(&sid, &header);
                                this.transcript_for_pane(&pane_for_confirm).update(
                                    cx,
                                    |transcript, _| {
                                        transcript.set_session_cwd(Some(cwd));
                                    },
                                );
                            });
                        }
                    });
                }
                Err(error) => {
                    let message = format!("Unable to update session workspace: {error}");
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.pending_project_override.remove(&session_id);
                                this.set_error(message, cx)
                            });
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Register `path` as a tracked project and select it for the active pane.
    /// Shared by the ⌘O project browser and the native folder picker.
    pub fn add_project_from_path(&mut self, path: String, cx: &mut Context<Self>) {
        let pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".to_string());
        // The server the project is added to: the one the browser was opened
        // for, never whichever server happens to be in front.
        let server_id = self.add_project_server_id();
        let client = server_id
            .as_deref()
            .map(|id| self.client_for_server(id))
            .unwrap_or_else(|| self.client_for_selected_server());
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| match client.projects.add(&path).await {
            Ok(project) => cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if !this.projects_iter().any(|p| p.id == project.id) {
                            if let Some(id) = server_id.clone() {
                                this.add_project_to_server(&id, project.clone());
                            } else {
                                this.edit_active_projects(|v| v.push(project.clone()));
                            }
                        }
                        this.select_project_for_pane(pane_id.clone(), project.id, cx);
                        crate::window::broadcast_settings_refresh(cx);
                    });
                }
            }),
            Err(error) => {
                let message = format!("Unable to add project: {error}");
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| this.set_error(message, cx));
                    }
                });
            }
        })
        .detach();
    }

    /// Adopt a project the server just created (blank init or clone) and
    /// select it for the active pane.
    ///
    /// Separate from `add_project_from_path`: there is no path to register —
    /// the server made the folder and already inserted the row, so this only
    /// mirrors it into local state. Closing the dialog lives here too, so the
    /// success path is one step and cannot half-finish.
    pub fn adopt_bootstrapped_project(&mut self, project: ProjectInfo, cx: &mut Context<Self>) {
        let pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".to_string());
        if !self.projects_iter().any(|p| p.id == project.id) {
            match self.add_project_server_id() {
                Some(id) => self.add_project_to_server(&id, project.clone()),
                None => self.edit_active_projects(|v| v.push(project.clone())),
            }
        }
        self.select_project_for_pane(pane_id, project.id, cx);
        crate::window::broadcast_settings_refresh(cx);
        self.close_new_project_dialog(cx);
    }

    /// Check out a branch in the selected pane's project and refresh its branch list.
    pub fn checkout_branch_for_pane(
        &mut self,
        pane_id: String,
        branch: String,
        cx: &mut Context<Self>,
    ) {
        // Switch in the session's own folder: a worktree session's cwd is its
        // worktree, not the project's main checkout.
        let session_cwd = self
            .active_session_for_pane(&pane_id)
            .and_then(|sid| self.sessions_iter().find(|s| s.id == sid))
            .map(|s| s.cwd.clone())
            .filter(|cwd| !cwd.is_empty());
        let Some(path) = session_cwd.or_else(|| {
            self.selected_project_for_pane(&pane_id)
                .map(|project| project.path)
        }) else {
            return;
        };
        if let Some(state) = self.workspace_pane_states.get_mut(&pane_id) {
            state.branch_pending = true;
            state.branch_cwd = Some(path.clone());
        }
        cx.notify();

        let client = self.client_for_pane(&pane_id);
        cx.spawn(async move |entity, cx| {
            let result = match client.git.checkout_branch(Some(&path), &branch).await {
                Ok(()) => client
                    .git
                    .list_branches(Some(&path))
                    .await
                    .map_err(|error| error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Some(state) = this.workspace_pane_states.get_mut(&pane_id) {
                            state.branch_pending = false;
                        }
                        match result {
                            Ok(branches) => {
                                if let Some(state) = this.workspace_pane_states.get_mut(&pane_id) {
                                    state.branches = Rc::from(branches.branches);
                                    state.branch_loaded = true;
                                    state.branch_is_git_repository = branches.is_git_repository;
                                }
                                this.refresh_file_tree(cx);
                            }
                            Err(error) => {
                                this.set_error(format!("Unable to switch branch: {error}"), cx)
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// "New worktree…" in the branch dropdown.
    ///
    /// If the pane's current session has no messages yet (the common "New
    /// Chat" → "New worktree…" flow), convert it in place: attach a fresh
    /// worktree/branch to the *same* session via `PATCH`-style attach, no
    /// new session row, no duplicate sidebar entry. Once a chat has
    /// messages its cwd is locked, so that case falls back to spawning a
    /// brand-new session rooted in a fresh worktree (server auto-derives
    /// the branch name) and opens it in this pane.
    pub fn new_worktree_for_pane(&mut self, pane_id: String, cx: &mut Context<Self>) {
        if !self.session_has_messages(&pane_id)
            && let Some(session_id) = self.active_session_for_pane(&pane_id)
        {
            self.attach_worktree_for_pane(pane_id, session_id, cx);
            return;
        }

        let Some(path) = self
            .selected_project_for_pane(&pane_id)
            .map(|project| project.path)
        else {
            return;
        };
        let session_project_id = self.pane_real_project_id(&pane_id);
        let approval_mode = self.pane_approval_mode(&pane_id);
        let thinking_level = self.pane_thinking_level(&pane_id);
        let selected_model = self.pane_selected_model(&pane_id);

        if let Some(state) = self.workspace_pane_states.get_mut(&pane_id) {
            state.branch_pending = true;
        }
        cx.notify();

        let worktree_server = self
            .pane_real_project_id(&pane_id)
            .and_then(|id| self.server_id_for_project(&id));
        let client = self.client_for_pane(&pane_id);
        cx.spawn(async move |entity, cx| {
            let result = client
                .sessions
                .create(CreateSessionDto {
                    cwd: Some(path),
                    project_id: session_project_id,
                    model_id: selected_model.as_ref().map(|model| model.model_id.clone()),
                    provider: selected_model.as_ref().map(|model| model.provider.clone()),
                    title: Some("New Chat".into()),
                    approval_mode: Some(approval_mode.value().to_string()),
                    thinking_level,
                    worktree: Some(CreateWorktreeSpec::default()),
                })
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Some(state) = this.workspace_pane_states.get_mut(&pane_id) {
                            state.branch_pending = false;
                        }
                        match result {
                            Ok(new_session) => {
                                // The new chat replaces this pane's transcript,
                                // so the chat it was showing keeps its position.
                                this.save_pane_scroll_position(&pane_id, cx);
                                this.apply_session_header_for_pane(&pane_id, &new_session, cx);
                                this.clear_error_for_pane(&pane_id, cx);
                                if this.active_pane_id.as_deref() == Some(pane_id.as_str()) {
                                    this.selected_session_id = Some(new_session.id.clone());
                                }
                                this.add_session_to_server(worktree_server.as_deref(), new_session.clone());
                                this.open_chat_tab_in_pane(
                                    &pane_id,
                                    new_session.id.clone(),
                                    "New Chat",
                                    cx,
                                );
                                this.restore_draft_for_pane(&pane_id, Some(&new_session.id), cx);
                                this.sync_workspace_webviews(cx);
                                this.transcript_for_pane(&pane_id).update(cx, |t, cx| {
                                    t.set_turns(Vec::new(), cx);
                                });
                            }
                            Err(error) => {
                                this.set_error(
                                    format!("Unable to create a worktree session: {error}"),
                                    cx,
                                );
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Attach a fresh worktree/branch to `session_id` in place — used when
    /// the pane's current session is still message-less, so re-rooting its
    /// cwd is safe (no history to mix with the new checkout).
    fn attach_worktree_for_pane(
        &mut self,
        pane_id: String,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.workspace_pane_states.get_mut(&pane_id) {
            state.branch_pending = true;
        }
        cx.notify();

        let client = self.client_for_session(&session_id);
        cx.spawn(async move |entity, cx| {
            let result = client
                .sessions
                .attach_worktree(&session_id, CreateWorktreeSpec::default())
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Some(state) = this.workspace_pane_states.get_mut(&pane_id) {
                            state.branch_pending = false;
                        }
                        match result {
                            Ok(updated_session) => {
                                this.apply_session_header_for_pane(&pane_id, &updated_session, cx);
                                this.clear_error_for_pane(&pane_id, cx);
                            }
                            Err(error) => {
                                this.set_error(
                                    format!("Unable to create a worktree session: {error}"),
                                    cx,
                                );
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Reload a pane's branch dropdown state against `cwd` — used after a
    /// worktree attach/create moves the pane onto a different checkout.
    pub(crate) fn reload_branches_for_pane(
        &mut self,
        pane_id: String,
        cwd: String,
        cx: &mut Context<Self>,
    ) {
        let mut seq = 0;
        if let Some(state) = self.workspace_pane_states.get_mut(&pane_id) {
            // A same-folder refresh keeps the current list on screen instead
            // of flashing the loading state.
            if state.branch_cwd.as_deref() != Some(cwd.as_str()) {
                state.branch_loaded = false;
            }
            state.branch_cwd = Some(cwd.clone());
            state.branch_request_seq += 1;
            seq = state.branch_request_seq;
        }
        let branch_client = self.client_for_pane(&pane_id);
        cx.spawn(async move |entity, cx| {
            let result = branch_client.git.list_branches(Some(&cwd)).await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Some(state) = this.workspace_pane_states.get_mut(&pane_id) {
                            // The pane may have moved to another folder while
                            // this was in flight; only the latest request wins.
                            if state.branch_cwd.as_deref() == Some(cwd.as_str())
                                && state.branch_request_seq == seq
                            {
                                state.branch_loaded = true;
                                if let Ok(branches) = result {
                                    state.branches = Rc::from(branches.branches);
                                    state.branch_is_git_repository = branches.is_git_repository;
                                }
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    pub fn load_projects(&mut self, cx: &mut Context<Self>) {
        let Some((env_id, url)) = self.active_env() else {
            return;
        };
        let client = self.client.clone();
        cx.spawn(async move |entity, cx| {
            if let Ok(projects) = client.projects.list().await {
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            if !this.is_env_active(&env_id)
                                || this.env_url(&env_id).as_deref() != Some(url.as_str())
                            {
                                return;
                            }
                            this.projects_by_env.insert(env_id, Rc::from(projects));
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
    }

    pub fn remove_project(&mut self, project_id: String, cx: &mut Context<Self>) {
        // Before the row goes: the lookup needs the project to still be listed.
        let client = self.client_for_project(&project_id);
        self.edit_active_projects( |v| v.retain(|p| p.id != project_id));
        if self
            .selected_project_id
            .as_deref()
            .is_some_and(|k| console_core::project_id_of_workspace_key(k) == project_id)
        {
            self.selected_project_id = None;
        }
        let belongs = |key: &Option<String>| {
            key.as_deref()
                .is_some_and(|k| console_core::project_id_of_workspace_key(k) == project_id)
        };
        self.project_workspace_roots.retain(|key, _| !belongs(key));
        self.project_active_panes.retain(|key, _| !belongs(key));
        let script_key_belongs =
            |key: &str| console_core::project_id_of_workspace_key(key) == project_id;
        self.project_scripts_by_project
            .retain(|key, _| !script_key_belongs(key));
        self.project_script_streams
            .retain(|(key, _), _| !script_key_belongs(key));
        // The removed project's stashed workspaces are gone, so any browser
        // tab it held is now unreferenced: close those views.
        self.sweep_unreferenced_browser_views(cx);
        for state in self.workspace_pane_states.values_mut() {
            if state
                .selected_project_id
                .as_deref()
                .is_some_and(|k| console_core::project_id_of_workspace_key(k) == project_id)
            {
                state.selected_project_id = None;
                state.branches = Rc::from([]);
                state.branch_loaded = false;
            }
        }
        cx.notify();

        cx.spawn(async move |entity, cx| {
            if let Err(error) = client.projects.remove(&project_id).await {
                let message = format!("Unable to remove project: {error}");
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| this.set_error(message, cx));
                    }
                });
            } else {
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |_, cx| crate::window::broadcast_settings_refresh(cx));
                    }
                });
            }
        })
        .detach();
    }
}
