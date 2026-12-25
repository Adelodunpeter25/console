//! Session bookkeeping: applying a loaded session's header to the UI,
//! persisting settings changes, answering agent questions, and loading a
//! session's messages into the transcript.

use std::collections::HashSet;
use std::rc::Rc;

use console_core::{
    ApprovalMode, ProjectInfo, ProjectInfoExt, SelectedModel, SessionHeader, SessionHeaderExt,
    SessionListItem, UpdateSessionDto,
};
use console_ui::utils::group_indices_by_project;
use gpui::{Context, Window};

use super::ConsoleDesktopApp;
use super::types::rc_slice_edit;
use super::user_prompt_history;

impl ConsoleDesktopApp {
    /// The provider recorded on a chat tab for `session_id`. Slim session rows
    /// no longer carry it, so the open tab is the source of truth.
    pub(crate) fn provider_for_session(&self, session_id: &str) -> Option<String> {
        let find = |root: &console_core::WorkspaceNode| {
            root.leaves().into_iter().find_map(|leaf| {
                leaf.tabs.iter().find_map(|tab| match tab {
                    console_core::WorkspaceTabConfig::Chat {
                        session_id: id,
                        provider,
                        ..
                    } if id == session_id && provider.as_deref().is_some_and(|p| !p.is_empty()) => {
                        provider.clone()
                    }
                    _ => None,
                })
            })
        };
        find(&self.workspace_root).or_else(|| {
            self.project_workspace_roots
                .values()
                .find_map(|root| find(root))
        })
    }

    /// Store a fresh session list and bring the Dock badge in line with it.
    /// Every place that replaces the list goes through here, so the badge can
    /// never drift from what the sidebar shows.
    pub(crate) fn set_session_list(
        &mut self,
        env_id: &str,
        sessions: Vec<SessionListItem>,
        cx: &mut Context<Self>,
    ) {
        // Decided on the fresh list, before it replaces the local one: the
        // server is the one that knows a chat finished while the app was away,
        // and a stale local copy would hide exactly that.
        let active = self
            .active_pane_id
            .as_deref()
            .and_then(|pane| self.active_session_for_pane(pane));
        let read_active = console_core::types::notification::fresh_list_needs_read(
            &sessions,
            active.as_deref(),
            self.is_window_active,
        );
        let titles_changed = self.sync_session_titles_in_panes(&sessions);
        // This server has now said what it holds, so the sweeps that read every
        // server's list may trust it, and its chats are known to live here —
        // which is what lets the next launch fetch them before any list answers.
        let first_answer = self.answered_servers.insert(env_id.to_string());
        let mut owners_changed = false;
        for session in &sessions {
            if self.session_env_hint.get(&session.id).map(String::as_str) != Some(env_id) {
                self.session_env_hint
                    .insert(session.id.clone(), env_id.to_string());
                owners_changed = true;
            }
        }
        if owners_changed {
            self.save_persisted_environments();
        }
        self.sessions_by_env
            .insert(env_id.to_string(), Rc::from(sessions));
        if titles_changed {
            self.persist_workspaces();
        }
        self.refresh_dock_badge();
        // A list refresh may be the first time we hear that a chat on screen is
        // working (after a reset, or a run started while disconnected). Attach
        // now instead of waiting for a reopen.
        if let Some(active) = active.as_deref()
            && self
                .sessions_by_env
                .get(env_id)
                .is_some_and(|list| list.iter().any(|s| s.id == active && s.status == "working"))
        {
            self.refresh_open_session_transcript(active, cx);
        }
        if read_active && let Some(active) = active.as_deref() {
            // The refresh this triggers returns the chat read, so it ends there.
            self.force_session_read(active, cx);
        }
        // A chat whose last load failed has a banner and an empty transcript.
        // Its server having just answered is the moment to try once more: the
        // failure was very likely that server not being reachable yet.
        if let Some(active) = active
            && self.session_errors.contains_key(&active)
            && self.chat_load_retried.insert(active.clone())
            && let Some(pane) = self.pane_showing_session(&active)
        {
            self.clear_error_for_session(&active, cx);
            self.load_session_messages_for_pane(pane, active, cx);
        }
        // A list landed, so a chat waiting for its owner may be loadable now.
        self.resume_pending_chat_loads(cx);
        self.schedule_list_save(env_id, cx);
        if first_answer {
            // Drafts only show for chats a list has named.
            self.refresh_draft_session_ids(cx);
        }
        if let Some(wanted) = self.open_when_listed.take() {
            if self.find_session(&wanted).is_some() {
                self.select_and_open_session(wanted, cx);
            } else {
                self.open_when_listed = Some(wanted);
            }
        }
    }

    /// Save a server's lists and model catalog for the next launch, a moment
    /// after they stop changing.
    pub(crate) fn schedule_list_save(&mut self, env_id: &str, cx: &mut Context<Self>) {
        const LIST_SAVE_DELAY: std::time::Duration = std::time::Duration::from_secs(5);
        if !self.list_save_pending.insert(env_id.to_string()) {
            return;
        }
        let env_id = env_id.to_string();
        cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(LIST_SAVE_DELAY).await;
            cx.update(|cx| {
                let Some(app) = entity.upgrade() else { return };
                app.update(cx, |this, _| {
                    this.list_save_pending.remove(&env_id);
                    // Removed meanwhile.
                    if this.env_url(&env_id).is_none() {
                        return;
                    }
                    if let Some(catalog) = this
                        .catalogs
                        .get_mut(&env_id)
                        .and_then(|catalog| catalog.take_unsaved())
                    {
                        crate::persistence::cache::save_catalog(&env_id, catalog);
                    }
                    // No fresh lists to save yet.
                    if !this.answered_servers.contains(&env_id) {
                        return;
                    }
                    if let Some(sessions) = this.sessions_by_env.get(&env_id) {
                        crate::persistence::cache::save_sessions(&env_id, sessions.to_vec());
                    }
                    if let Some(projects) = this.projects_by_env.get(&env_id) {
                        crate::persistence::cache::save_projects(&env_id, projects.to_vec());
                    }
                });
            });
        })
        .detach();
    }

    /// Show every server's saved lists and model catalog until its own answer
    /// arrives.
    pub(crate) fn paint_saved_lists(&mut self, cx: &mut Context<Self>) {
        for env in &self.environments {
            let env_id = env.id.clone();
            cx.spawn(async move |entity, cx| {
                let server_id = env_id.clone();
                let ((sessions, projects), catalog) = cx
                    .background_executor()
                    .spawn(async move {
                        (
                            crate::persistence::cache::load_lists(&server_id),
                            crate::persistence::cache::load_catalog(&server_id),
                        )
                    })
                    .await;
                cx.update(|cx| {
                    let Some(app) = entity.upgrade() else { return };
                    app.update(cx, |this, cx| {
                        if this.env_url(&env_id).is_none() {
                            return;
                        }
                        this.catalogs
                            .entry(env_id.clone())
                            .or_default()
                            .fill_from_saved(catalog);
                        cx.notify();
                        if this.answered_servers.contains(&env_id) {
                            return;
                        }
                        if let Some(projects) = projects
                            && !this.projects_by_env.contains_key(&env_id)
                        {
                            this.projects_by_env
                                .insert(env_id.clone(), Rc::from(projects));
                        }
                        if let Some(sessions) = sessions
                            && !this.sessions_by_env.contains_key(&env_id)
                        {
                            this.sessions_by_env
                                .insert(env_id.clone(), Rc::from(sessions));
                        }
                    });
                });
            })
            .detach();
        }
    }

    /// Load every pane's chat that was waiting for its server to be known.
    /// Chats waiting on a pane that no longer shows them are dropped: the load
    /// would overwrite another chat's transcript.
    pub(crate) fn resume_pending_chat_loads(&mut self, cx: &mut Context<Self>) {
        if self.pending_chat_loads.is_empty() {
            return;
        }
        let shown: Vec<(String, String)> = self
            .pending_chat_loads
            .iter()
            .filter(|(pane_id, session_id)| {
                self.active_session_for_pane(pane_id).as_deref() == Some(session_id.as_str())
            })
            .cloned()
            .collect();
        self.pending_chat_loads = shown.into_iter().collect();
        let ready: Vec<(String, String)> = self
            .pending_chat_loads
            .iter()
            .filter(|(_, session_id)| self.env_id_for_session(session_id).is_some())
            .cloned()
            .collect();
        for (pane_id, session_id) in ready {
            self.pending_chat_loads
                .remove(&(pane_id.clone(), session_id.clone()));
            self.load_session_messages_for_pane(pane_id, session_id, cx);
        }
        // Every server has answered and none of them holds these chats, so they
        // are not coming: say so instead of leaving the pane loading forever.
        if !self.servers_still_unanswered() {
            let orphans: Vec<(String, String)> = self.pending_chat_loads.iter().cloned().collect();
            for (pane_id, session_id) in orphans {
                self.pending_chat_loads
                    .remove(&(pane_id.clone(), session_id.clone()));
                self.ensure_transcript_for_pane(&pane_id, cx)
                    .update(cx, |t, cx| t.set_loading(false, cx));
                self.set_error_for_session(
                    &session_id,
                    "Unable to load session: its server did not list it.",
                    cx,
                );
            }
        }
    }

    /// Recount the Dock badge from the current session list. Called after any
    /// local edit that changes a chat's unread or settled state, so the badge
    /// follows an optimistic change at once instead of at the next refresh.
    pub(crate) fn refresh_dock_badge(&self) {
        // Every server counts: a chat that needs you on another server is
        // still a chat that needs you.
        let total: usize = self
            .sessions_by_env
            .values()
            .map(|sessions| console_core::types::notification::badge_count(sessions))
            .sum();
        super::macos_notifications::set_dock_badge(total);
    }

    /// Reload every server's chats and projects. Each answer is applied only
    /// if its server is still saved at the same address, so a server that was
    /// removed or re-pointed mid-request never gets another's list.
    pub fn load_sessions(&mut self, cx: &mut Context<Self>) {
        self.load_all_environment_sessions(cx);
    }

    pub(crate) fn begin_session_rename(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(title) = self
            .find_session(&session_id)
            .map(|session| session.display_title().to_string())
        else {
            return;
        };

        self.session_rename_id = Some(session_id);
        self.session_rename_input.update(cx, |input, cx| {
            input.set_content(title, cx);
            input.select_all_text(cx);
        });
        let focus = self.session_rename_input.read(cx).focus();
        window.on_next_frame(move |window, cx| window.focus(&focus, cx));
        cx.notify();
    }

    pub(crate) fn cancel_session_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session_rename_id.take().is_some() {
            let focus = self.active_composer_input().read(cx).focus();
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    pub(crate) fn commit_session_rename(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.session_rename_id.take() else {
            return;
        };
        let title = self
            .session_rename_input
            .read(cx)
            .content()
            .trim()
            .to_owned();
        if title.is_empty() {
            cx.notify();
            return;
        }
        let Some(current_title) = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .map(|session| session.title.as_str())
        else {
            return;
        };
        if current_title == title {
            cx.notify();
            return;
        }
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.title = title.clone();
            }
        });
        console_ui::workspace::ops::rename_tabs(
            &mut self.workspace_root,
            |tab| {
                matches!(tab, console_core::WorkspaceTabConfig::Chat { session_id: tab_session_id, .. }
                    if tab_session_id == &session_id)
            },
            title.clone(),
        );
        for root in self.project_workspace_roots.values_mut() {
            console_ui::workspace::ops::rename_tabs(
                root,
                |tab| {
                    matches!(tab, console_core::WorkspaceTabConfig::Chat { session_id: tab_session_id, .. }
                        if tab_session_id == &session_id)
                },
                title.clone(),
            );
        }
        cx.notify();

        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            if let Err(error) = client
                .sessions
                .update(
                    &session_id,
                    UpdateSessionDto {
                        title: Some(title),
                        cwd: None,
                        project_id: None,
                        model_id: None,
                        provider: None,
                        approval_mode: None,
                        thinking_level: None,
                        pinned: None,
                    },
                )
                .await
            {
                let message = format!("Unable to rename session: {error}");
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.set_error_for_session(&session_id, message, cx)
                        });
                    }
                });
            }
        })
        .detach();
    }

    pub fn start_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_visible = true;
        self.sidebar_search_active = true;
        if self.sidebar_search_query.is_empty() {
            self.sidebar_search_input.update(cx, |input, cx| {
                input.clear(cx);
            });
        } else {
            self.sidebar_search_input.update(cx, |input, cx| {
                input.select_all_text(cx);
            });
        }
        let focus = self.sidebar_search_input.read(cx).focus();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn clear_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_search_active = false;
        self.sidebar_search_query.clear();
        self.sidebar_search_task = None;
        self.sidebar_search_input.update(cx, |input, cx| {
            input.clear(cx);
        });
        let focus = self.active_composer_input().read(cx).focus();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn reset_or_close_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_text = !self.sidebar_search_input.read(cx).content().is_empty();
        if has_text {
            self.sidebar_search_query.clear();
            self.sidebar_search_task = None;
            self.sidebar_search_input.update(cx, |input, cx| {
                input.clear(cx);
            });
            let focus = self.sidebar_search_input.read(cx).focus();
            window.focus(&focus, cx);
            cx.notify();
        } else {
            self.clear_sidebar_search(window, cx);
        }
    }

    pub fn open_first_search_result(&mut self, cx: &mut Context<Self>) {
        let ids = self.visible_session_ids();
        if let Some(first_id) = ids.into_iter().next() {
            self.select_and_open_session(first_id, cx);
        }
    }

    pub fn on_sidebar_search_query_changed(&mut self, query: String, cx: &mut Context<Self>) {
        self.sidebar_search_query = query.clone();
        self.sidebar_list_state.scroll_to_reveal_item(0);
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            self.sidebar_search_task = None;
            cx.notify();
            return;
        }
        let server_ids: Vec<String> = self.environments.iter().map(|e| e.id.clone()).collect();
        self.sidebar_search_task = Some(cx.spawn(async move |entity, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(150))
                .await;
            // Every saved server answers; one that is down just adds nothing.
            let searches = server_ids.into_iter().map(|id| {
                let query = trimmed.clone();
                async move {
                    let client = console_core::connections::shared().get(&id)?;
                    let results = client.sessions.search_by_title(&query).await.ok()?;
                    Some((id, results))
                }
            });
            let answers = futures::future::join_all(searches).await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if this.sidebar_search_query.trim() != trimmed {
                            return;
                        }
                        for (id, results) in answers.into_iter().flatten() {
                            this.merge_sidebar_search_results(&id, results, cx);
                        }
                    });
                }
            });
        }));
        cx.notify();
    }

    pub fn merge_sidebar_search_results(
        &mut self,
        env_id: &str,
        server_sessions: Vec<SessionListItem>,
        cx: &mut Context<Self>,
    ) {
        let existing_ids: HashSet<String> = self.sessions_iter().map(|s| s.id.clone()).collect();
        let new_sessions: Vec<SessionListItem> = server_sessions
            .into_iter()
            .filter(|s| !existing_ids.contains(&s.id))
            .collect();
        if !new_sessions.is_empty() {
            rc_slice_edit(
                self.sessions_by_env
                    .entry(env_id.to_string())
                    .or_insert_with(|| Rc::from([])),
                |all| all.extend(new_sessions),
            );
        }
        cx.notify();
    }

    pub(crate) fn toggle_pin_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let Some(current) = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .map(|session| session.pinned_at.is_some())
        else {
            return;
        };
        let pinned = !current;
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.pinned_at = if pinned {
                    Some(chrono::Utc::now().timestamp_millis())
                } else {
                    None
                };
                // Pinned and settled/snoozed are mutually exclusive.
                if pinned {
                    session.settled_at = None;
                    session.snoozed_until = None;
                }
            }
        });
        cx.notify();

        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            match client
                .sessions
                .update(
                    &session_id,
                    UpdateSessionDto {
                        title: None,
                        cwd: None,
                        project_id: None,
                        model_id: None,
                        provider: None,
                        approval_mode: None,
                        thinking_level: None,
                        pinned: Some(pinned),
                    },
                )
                .await
            {
                Ok(header) => {
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.update_sessions(|sessions| {
                                    if let Some(session) =
                                        sessions.iter_mut().find(|session| session.id == session_id)
                                    {
                                        session.pinned_at = header.pinned_at;
                                        session.settled_at = header.settled_at;
                                        session.snoozed_until = header.snoozed_until;
                                    }
                                });
                                cx.notify();
                            });
                        }
                    });
                }
                Err(error) => {
                    let message = format!("Unable to update pin: {error}");
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.set_error_for_session(&session_id, message, cx)
                            });
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Settle a chat (optimistic, like the pin toggle). The server refuses
    /// while a run is in flight or a prompt is queued; the local mark rolls
    /// back and the server's message shows on the error banner.
    pub(crate) fn settle_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.set_settled(session_id, true, cx);
    }

    /// Bring a settled chat back to active. Unsettling has no busy limit.
    pub(crate) fn unsettle_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.set_settled(session_id, false, cx);
    }

    /// Snooze a chat until an absolute deadline (optimistic, like settle).
    /// The server refuses a running, queued, or settled chat; the local mark
    /// rolls back and the server's message shows on the error banner.
    pub(crate) fn open_snooze_custom(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = cx.entity().downgrade();
        self.snooze_custom_panel
            .update(cx, |panel, cx| panel.open(session_id, app, window, cx));
    }

    pub(crate) fn snooze_session(
        &mut self,
        session_id: String,
        until_ms: i64,
        cx: &mut Context<Self>,
    ) {
        let Some(previous) = self
            .sessions_iter()
            .find(|s| s.id == session_id)
            .map(|s| (s.snoozed_until, s.settled_at, s.pinned_at))
        else {
            return;
        };
        self.update_sessions(|sessions| {
            if let Some(s) = sessions.iter_mut().find(|s| s.id == session_id) {
                s.snoozed_until = Some(until_ms);
                s.settled_at = None;
                s.pinned_at = None;
            }
        });
        self.refresh_dock_badge();
        cx.notify();
        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        let sid = session_id.clone();
        cx.spawn(
            async move |_e, cx| match client.sessions.snooze(&sid, until_ms).await {
                Ok(()) => {
                    let _ = cx.update(|cx| {
                        if let Some(a) = entity.upgrade() {
                            a.update(cx, |this, cx| {
                                this.refresh_dock_badge();
                                cx.notify();
                            });
                        }
                    });
                }
                Err(error) => {
                    let msg = format!("Unable to snooze the session: {error}");
                    let _ = cx.update(|cx| {
                        if let Some(a) = entity.upgrade() {
                            a.update(cx, |this, cx| {
                                this.update_sessions(|sessions| {
                                    if let Some(s) = sessions.iter_mut().find(|s| s.id == sid) {
                                        s.snoozed_until = previous.0;
                                        s.settled_at = previous.1;
                                        s.pinned_at = previous.2;
                                    }
                                });
                                this.refresh_dock_badge();
                                this.set_error_for_session(&sid, msg, cx);
                                cx.notify();
                            });
                        }
                    });
                }
            },
        )
        .detach();
    }

    /// Bring a snoozed chat back now (optimistic, like unsettle).
    pub(crate) fn unsnooze_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let Some(previous) = self
            .sessions_iter()
            .find(|s| s.id == session_id)
            .map(|s| s.snoozed_until)
        else {
            return;
        };
        self.update_sessions(|sessions| {
            if let Some(s) = sessions.iter_mut().find(|s| s.id == session_id) {
                s.snoozed_until = None;
            }
        });
        self.refresh_dock_badge();
        cx.notify();
        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        let sid = session_id.clone();
        cx.spawn(async move |_e, cx| {
            if let Err(error) = client.sessions.unsnooze(&sid).await {
                let msg = format!("Unable to unsnooze the session: {error}");
                let _ = cx.update(|cx| {
                    if let Some(a) = entity.upgrade() {
                        a.update(cx, |this, cx| {
                            this.update_sessions(|sessions| {
                                if let Some(s) = sessions.iter_mut().find(|s| s.id == sid) {
                                    s.snoozed_until = previous;
                                }
                            });
                            this.refresh_dock_badge();
                            this.set_error_for_session(&sid, msg, cx);
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
    }

    /// The focused chat a session shortcut acts on: the active pane's chat,
    /// falling back to the last session picked in the sidebar. Drafts are
    /// excluded: the sidebar and workspace treat them differently from
    /// saved sessions.
    pub(crate) fn focused_session_id(&self) -> Option<String> {
        let pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".to_string());
        let session_id = self
            .active_session_for_pane(&pane_id)
            .or_else(|| self.selected_session_id.clone())?;
        if self.sidebar_draft_ids.contains(&session_id) {
            return None;
        }
        Some(session_id)
    }

    /// Toggle the pinned mark on the chat the user is looking at.
    pub(crate) fn toggle_pin_selected_session(&mut self, cx: &mut Context<Self>) {
        if let Some(session_id) = self.focused_session_id() {
            self.toggle_pin_session(session_id, cx);
        }
    }

    /// Toggle the settled mark on the chat the user is looking at: the active
    /// pane's chat, falling back to the last session picked in the sidebar.
    /// A settled chat comes back to active; an active one files away.
    pub(crate) fn toggle_settle_selected_session(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.focused_session_id() else {
            return;
        };
        let settled = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .is_some_and(|session| session.settled_at.is_some());
        self.set_settled(session_id, !settled, cx);
    }

    /// Delete a session. The server removes it first; only then do its tabs,
    /// workspace and cached state go, so a refused delete changes nothing.
    pub(crate) fn delete_session(&mut self, id: String, cx: &mut Context<Self>) {
        let client = self.client_for_session(&id);
        let del_id = id;
        cx.spawn(async move |entity, cx| {
            if let Err(error) = client.sessions.delete(&del_id).await {
                let message = format!("Unable to delete the session: {error}");
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| this.set_error(message, cx));
                    }
                });
                return;
            }
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| this.finish_delete_session(del_id, cx));
                }
            });
        })
        .detach();
    }

    /// Local teardown for a session the server has already deleted.
    fn finish_delete_session(&mut self, id: String, cx: &mut Context<Self>) {
        // The owning server is read first: once the chat leaves the lists and
        // its hint is dropped below, nothing says which server held it.
        if let Some(env_id) = self.env_id_for_session(&id) {
            self.forget_session_caches(&env_id, &id);
        }
        let closed = self.closed_chat(&id);
        self.edit_all_sessions(|v| v.retain(|s| s.id != id));
        self.refresh_dock_badge();
        // The chat is gone, so its remembered position is too.
        self.forget_transcript_scroll_position(&id, cx);
        self.close_matching_workspace_tabs(|t| t.id() == format!("chat:{id}"), cx);
        for root in self.project_workspace_roots.values_mut() {
            console_ui::workspace::ops::close_matching_tabs(root, |t| {
                t.id() == format!("chat:{id}")
            });
        }
        // Deleting a chat removes its own desk with it (worktree desks too,
        // once their last chat goes).
        self.sweep_dead_workspaces(Some(closed), cx);
        // Drop all run-derived state for the deleted session.
        self.running_sessions.remove(&id);
        self.pending_questions.remove(&id);
        self.question_selected.remove(&id);
        self.agent_notices.remove(&id);
        if self.selected_session_id.as_deref() == Some(&id) {
            self.selected_session_id = self
                .active_pane_id
                .as_deref()
                .and_then(|pane_id| self.active_session_for_pane(pane_id));
            let pane_id = self
                .active_pane_id
                .clone()
                .unwrap_or_else(|| "pane-main".to_string());
            let composer = self.composer_for_pane(&pane_id);
            let transcript = self.transcript_for_pane(&pane_id);
            composer.update(cx, |input, cx| {
                input.set_prompt_history(Vec::new(), cx);
            });
            transcript.update(cx, |t, cx| {
                t.set_turns(Vec::new(), cx);
            });
            if let Some(next_id) = self.selected_session_id.clone() {
                self.load_session_messages_for_pane(pane_id, next_id, cx);
            }
        }
        self.refresh_file_tree(cx);
        cx.notify();
    }

    /// Delete the currently focused chat session. If the session is running
    /// an active task/agent, presents a confirmation dialog first to prevent
    /// unintentional interruption; otherwise soft-deletes it immediately.
    pub(crate) fn delete_selected_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.focused_session_id() else {
            return;
        };

        if self.is_session_running(&session_id) {
            let session_title = self
                .sessions_iter()
                .find(|s| s.id == session_id)
                .map(|s| s.title.clone())
                .unwrap_or_else(|| "Untitled".to_string());
            let to_delete = session_id;
            let entity = cx.entity().downgrade();
            crate::window::confirm_then(
                window,
                cx,
                &format!("Delete \"{session_title}\"?"),
                move |_window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.delete_session(to_delete, cx);
                        });
                    }
                },
            );
        } else {
            self.delete_session(session_id, cx);
        }
    }

    fn set_settled(&mut self, session_id: String, settled: bool, cx: &mut Context<Self>) {
        let Some(previous) = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .map(|session| (session.settled_at, session.pinned_at))
        else {
            return;
        };
        // Settling the chat on screen hands the pane to its next neighbour in
        // the same project group (previous when it was last) instead of
        // leaving an empty desk. Captured before the optimistic mark, which
        // is what the visible list excludes.
        let settle_replacement: Option<String> = if settled
            && (self.selected_session_id.as_deref() == Some(session_id.as_str())
                || self.focused_session_id().as_deref() == Some(session_id.as_str()))
        {
            let (merged_sessions, merged_projects, _) = self.merged_sidebar_data();
            let project_of = |id: &str| -> Option<String> {
                merged_sessions
                    .iter()
                    .find(|s| s.id == id)
                    .and_then(|session| {
                        merged_projects
                            .iter()
                            .find(|project| project.matches_session(session))
                            .map(|project| project.id.clone())
                    })
            };
            let own_project = project_of(&session_id);
            let ids = self.visible_session_ids();
            let pos = ids.iter().position(|id| id == &session_id);
            let same_project = |id: &str| project_of(id) == own_project;
            pos.and_then(|pos| {
                ids[pos + 1..]
                    .iter()
                    .find(|id| same_project(id))
                    .or_else(|| ids[..pos].iter().rev().find(|id| same_project(id)))
            })
            .cloned()
            .filter(|id| id != &session_id)
        } else {
            None
        };
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.settled_at = if settled {
                    Some(chrono::Utc::now().timestamp_millis())
                } else {
                    None
                };
                // Pinned and settled are mutually exclusive: settling unpins.
                if settled {
                    session.pinned_at = None;
                    session.snoozed_until = None;
                }
            }
        });
        // A settled chat drops out of the Dock badge count, an unsettled one
        // comes back into it.
        self.refresh_dock_badge();
        cx.notify();

        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            let outcome = if settled {
                client.sessions.settle(&session_id).await
            } else {
                client.sessions.unsettle(&session_id).await
            };
            match outcome {
                Ok(()) => {
                    if settled {
                        let sid = session_id.clone();
                        let replacement = settle_replacement.clone();
                        let _ = cx.update(|cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, cx| {
                                    this.close_session_chat_tabs(&sid, cx);
                                    // Settling closes the whole workspace, not
                                    // just the chat tab: splits, terminals and
                                    // browsers go with it.
                                    let closed = this.closed_chat(&sid);
                                    this.sweep_dead_workspaces(Some(closed), cx);
                                    // Only when closing left the pane without a
                                    // chat (a sibling tab may already have taken
                                    // it) does the captured neighbour open, so
                                    // settling some other chat never steals focus.
                                    if let Some(next_id) = replacement
                                        && this.selected_session_id.as_deref()
                                            != Some(next_id.as_str())
                                        && this
                                            .selected_session_id
                                            .as_deref()
                                            .is_none_or(|selected| selected == sid)
                                    {
                                        this.select_and_open_session(next_id, cx);
                                    }
                                    cx.notify();
                                });
                            }
                        });
                    }
                }
                Err(error) => {
                    let message = format!("Unable to settle: {error}");
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                // Roll the optimistic mark back before
                                // showing the server's refusal.
                                this.update_sessions(|sessions| {
                                    if let Some(session) =
                                        sessions.iter_mut().find(|session| session.id == session_id)
                                    {
                                        (session.settled_at, session.pinned_at) = previous;
                                    }
                                });
                                this.refresh_dock_badge();
                                this.set_error_for_session(&session_id, message, cx)
                            });
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Persist a settings change (model, provider, approval mode) on a pane's
    /// active session. Surfaces failures through the error banner.
    pub fn update_session_settings_for_pane(
        &mut self,
        pane_id: String,
        payload: UpdateSessionDto,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.active_session_for_pane(&pane_id) else {
            return;
        };

        // Optimistically sync provider changes to open chat tabs, local session state, and usage meter
        if let Some(ref prov) = payload.provider
            && !prov.is_empty()
        {
            console_ui::workspace::ops::sync_chat_provider(
                &mut self.workspace_root,
                |tab| {
                    matches!(tab, console_core::WorkspaceTabConfig::Chat { session_id: sid, .. }
                            if sid == &session_id)
                },
                prov.clone(),
            );
            for root in self.project_workspace_roots.values_mut() {
                console_ui::workspace::ops::sync_chat_provider(
                    root,
                    |tab| {
                        matches!(tab, console_core::WorkspaceTabConfig::Chat { session_id: sid, .. }
                                if sid == &session_id)
                    },
                    prov.clone(),
                );
            }
            self.persist_workspaces();
            self.maybe_fetch_usage(&session_id, cx);
            self.fetch_context_usage(&session_id, cx);
            cx.notify();
        }

        if payload.thinking_level.is_some() {
            cx.notify();
        }

        let client = self.client_for_pane(&pane_id);
        let entity = cx.entity().downgrade();
        let sid = session_id.clone();
        let pid = pane_id;
        cx.spawn(
            async move |_entity, cx| match client.sessions.update(&sid, payload).await {
                Ok(header) => {
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                // The pane may have moved to another chat while
                                // the request was in flight; its reply belongs
                                // to the chat it changed, not the new one.
                                if this.active_session_for_pane(&pid).as_deref()
                                    != Some(sid.as_str())
                                {
                                    return;
                                }
                                this.apply_session_header_for_pane(&pid, &header, cx);
                                cx.notify();
                            });
                        }
                    });
                }
                Err(error) => {
                    let message = format!("Unable to update session settings: {error}");
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.set_error_for_session(&sid, message, cx)
                            });
                        }
                    });
                }
            },
        )
        .detach();
    }

    /// Answer the pending question owned by `session_id`. The id is resolved
    /// by the caller (the pane whose card rendered the question) so focus in
    /// another split can never retarget the answer.
    pub fn answer_pending_question_for_session(
        &mut self,
        session_id: String,
        answer: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let Some(question) = self.pending_questions.remove(&session_id) else {
            return;
        };
        if answer
            .as_str()
            .map(|value| value.trim().is_empty())
            .unwrap_or(false)
        {
            self.set_pending_question_for_session(&session_id, Some(question));
            return;
        }
        self.send_question_answer(session_id, question, answer, cx);
    }

    /// Skip the pending question owned by `session_id`. The server records an
    /// empty answer as "User skipped this question." Required questions
    /// (`skippable == false`) cannot be skipped.
    pub fn skip_pending_question_for_session(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(question) = self.pending_questions.remove(&session_id) else {
            return;
        };
        if question.skippable == Some(false) {
            self.set_pending_question_for_session(&session_id, Some(question));
            return;
        }
        self.send_question_answer(
            session_id,
            question,
            serde_json::Value::String(String::new()),
            cx,
        );
    }

    fn send_question_answer(
        &mut self,
        session_id: String,
        question: console_core::AskQuestionRequest,
        answer: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let request_id = question.request_id.clone();
        let restore_question = question.clone();
        // Suppress a bootstrap that lands while the answer is in flight; a
        // refusal removes this again so the card can come back.
        self.answered_question_ids.insert(request_id.clone());
        self.clear_question_selected_for_session(&session_id);
        self.clear_question_inputs_for_session(&session_id, cx);
        self.clear_error_for_session(&session_id, cx);
        if let Some(ans_str) = answer.as_str()
            && ans_str == "Approve"
            && question.question.contains("Full Access")
        {
            let pane_ids: Vec<String> = self.workspace_pane_states.keys().cloned().collect();
            for pane_id in pane_ids {
                if self.active_session_for_pane(&pane_id).as_deref() == Some(&session_id) {
                    self.set_pane_approval_mode(&pane_id, console_core::ApprovalMode::FullAccess);
                }
            }
        }
        cx.notify();

        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let result = client
                .runs
                .answer_question(
                    &session_id,
                    console_core::AnswerQuestionDto {
                        request_id: request_id.clone(),
                        answer,
                    },
                )
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| match result {
                        Ok(()) => {}
                        Err(error) => {
                            // The agent is still waiting: put its card back and
                            // stop suppressing it from reloads.
                            this.answered_question_ids.remove(&request_id);
                            this.set_pending_question_for_session(
                                &session_id,
                                Some(restore_question),
                            );
                            this.set_error_for_session(
                                &session_id,
                                format!("Unable to answer the agent question: {error}"),
                                cx,
                            );
                        }
                    });
                }
            });
        })
        .detach();
    }

    /// Apply a session header to one pane's controls, plus shared title/sidebar
    /// metadata and that pane's project picker.
    pub(crate) fn apply_session_header_for_pane(
        &mut self,
        pane_id: &str,
        header: &SessionHeader,
        cx: &mut Context<Self>,
    ) {
        if !header.model_id.is_empty() && !header.provider.is_empty() {
            self.set_pane_model(
                pane_id,
                Some(SelectedModel {
                    provider: header.provider.clone(),
                    model_id: header.model_id.clone(),
                }),
            );
        }
        self.set_pane_approval_mode(pane_id, ApprovalMode::from_value(&header.approval_mode));
        if let Some(level) = header
            .thinking_level
            .as_deref()
            .and_then(console_core::ThinkingLevel::from_str)
        {
            self.set_pane_thinking_level(pane_id, Some(level));
        }

        let (found_session, renamed) = self
            .update_sessions(|sessions| {
                if let Some(session) = sessions.iter_mut().find(|session| session.id == header.id) {
                    let renamed = !header.title.trim().is_empty() && session.title != header.title;
                    *session = console_core::types::session::session_list_item_from_header(header);
                    (true, renamed)
                } else {
                    (false, false)
                }
            })
            .into_iter()
            .fold((false, false), |acc, r| (acc.0 || r.0, acc.1 || r.1));
        if found_session {
            if renamed {
                console_ui::workspace::ops::rename_tabs(
                    &mut self.workspace_root,
                    |tab| {
                        matches!(tab, console_core::WorkspaceTabConfig::Chat { session_id, .. }
                            if session_id == &header.id)
                    },
                    header.title.clone(),
                );
                for root in self.project_workspace_roots.values_mut() {
                    console_ui::workspace::ops::rename_tabs(
                        root,
                        |tab| {
                            matches!(tab, console_core::WorkspaceTabConfig::Chat { session_id, .. }
                                if session_id == &header.id)
                        },
                        header.title.clone(),
                    );
                }
                cx.notify();
            }
            // Sync provider changes to all open chat tabs for this session.
            if !header.provider.is_empty() {
                console_ui::workspace::ops::sync_chat_provider(
                    &mut self.workspace_root,
                    |tab| {
                        matches!(tab, console_core::WorkspaceTabConfig::Chat { session_id, .. }
                            if session_id == &header.id)
                    },
                    header.provider.clone(),
                );
                for root in self.project_workspace_roots.values_mut() {
                    console_ui::workspace::ops::sync_chat_provider(
                        root,
                        |tab| {
                            matches!(tab, console_core::WorkspaceTabConfig::Chat { session_id, .. }
                                if session_id == &header.id)
                        },
                        header.provider.clone(),
                    );
                }
                cx.notify();
            }
        }

        // A confirmed pick retires the pending override so later headers flow
        // through normally; anything still pending keeps protecting reopens.
        if self
            .pending_project_override
            .get(&header.id)
            .is_some_and(|ov| ov.as_deref() == header.project_id.as_deref())
        {
            self.pending_project_override.remove(&header.id);
        }

        // Keep the footer's project picker in step with the loaded chat: the
        // session's project, resolved by cwd path first (the backend only
        // persists `cwd` when the workspace changes), then by project id.
        self.sync_project_from_session_for_pane(pane_id, header, cx);

        // The footer's branches describe the session's own folder (a worktree
        // session's cwd differs from its project path), so keep them loaded
        // against that — skipped when already loaded for this folder.
        if !header.cwd.is_empty()
            && !self.pending_project_override.contains_key(&header.id)
            && self.pane_workspace_key(pane_id).is_some()
            && self
                .workspace_pane_states
                .get(pane_id)
                .is_some_and(|state| state.branch_cwd.as_deref() != Some(header.cwd.as_str()))
        {
            self.reload_branches_for_pane(pane_id.to_string(), header.cwd.clone(), cx);
        }

        self.maybe_fetch_usage(&header.id, cx);
        self.fetch_context_usage(&header.id, cx);

        // Tool-call rows render paths relative to the session's working
        // directory; empty when the backend has not reported one yet.
        let cwd = (!header.cwd.is_empty()).then(|| header.cwd.clone());
        self.transcript_for_pane(pane_id)
            .update(cx, |transcript, _| {
                transcript.set_session_id(Some(header.id.clone()));
                // This chat's images come from the server it lives on.
                console_ui::chat::set_session_image_client(
                    &header.id,
                    &self.client_for_session(&header.id),
                );
                // This chat's HTML pages come from the server it lives on.
                console_ui::chat::set_session_html_client(
                    &header.id,
                    &self.client_for_session(&header.id),
                );
                transcript.set_session_cwd(cwd);
            });

        self.refresh_file_tree(cx);
    }

    /// Point a pane's project picker at the project a loaded session belongs
    /// to, so opening a chat never shows a stale "No project".
    fn sync_project_from_session_for_pane(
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

    pub fn select_and_open_session(&mut self, id: String, cx: &mut Context<Self>) {
        self.close_pull_requests(cx);
        super::macos_notifications::clear_for_session(&id);
        let active_pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".to_string());
        let prev_sid = self.active_session_for_pane(&active_pane_id);

        // The chat this pane is showing keeps its position: the new one
        // replaces its transcript.
        if let Some(prev_sid) = prev_sid.as_deref() {
            self.save_transcript_scroll_position_for_pane(&active_pane_id, prev_sid, cx);
            if prev_sid != id {
                self.save_current_session_layout(cx);
            }
        }

        let target_session = self.sessions_iter().find(|s| s.id == id).cloned();
        if let Some(server) = self.env_id_for_session(&id) {
            self.note_last_chat_server(&server);
        }
        let is_different_project = self.switch_workspace_for_session(&id, &active_pane_id, cx);

        self.selected_session_id = Some(id.clone());
        // A parked workspace has no chat tab left; the chat belongs in its first
        // pane, not in whichever split was focused when it was parked.
        if self.workspace_chat().is_none()
            && let Some(first) = self.workspace_root.first_leaf().map(|leaf| leaf.id.clone())
        {
            self.active_pane_id = Some(first);
        }
        let title = target_session
            .as_ref()
            .map(|s| s.display_title().to_string())
            .unwrap_or_else(|| "Chat".to_string());
        self.open_chat_tab(id.clone(), title, cx);
        // The swapped-in tree decides which webview may stay on screen.
        self.sync_workspace_webviews(cx);

        if !is_different_project && prev_sid.as_deref() == Some(&id) {
            // Already on screen, so nothing reloads. Opening it from a banner
            // is the user looking at the result, so report the read here: the
            // loader is what reports it for every other way of opening a chat.
            self.report_session_read(&id, cx);
            cx.notify();
            return;
        }

        self.sidebar_draft_ids.remove(&id);
        // open_chat_tab may have redirected the active pane (chat already open
        // in another split, or a workspace swap); restore into the pane that
        // actually shows the chat or the draft saves under the wrong key.
        let restore_pane = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| active_pane_id.clone());
        self.restore_draft_for_pane(&restore_pane, Some(&id), cx);
        // Reopening the chat this pane already shows (a worktree launch
        // re-homing it to its own desk) must not blank it first: the transcript
        // below replaces the turns in place, so wiping here only flashes an
        // empty pane and drops the scroll the user was reading.
        if prev_sid.as_deref() != Some(id.as_str()) {
            self.ensure_transcript_for_pane(&restore_pane, cx)
                .update(cx, |t, cx| {
                    t.set_turns(Vec::new(), cx);
                    t.clear_session_changes(cx);
                });
        }
        self.restore_session_layout(&id, cx);
        self.load_session_messages(id.clone(), cx);
        self.load_session_pull_requests(id, cx);
        cx.notify();
    }

    /// Visible sidebar session ids top-to-bottom, mirroring the sidebar
    /// render: collapsed project groups are skipped.
    pub fn visible_session_ids(&self) -> Vec<String> {
        let (sessions, projects, _) = self.merged_sidebar_data();
        let timestamp = |index: usize| sessions[index].sort_timestamp();
        let is_live_pinned = |index: usize| sessions[index].pinned_at.is_some();
        let is_searching =
            self.sidebar_search_active && !self.sidebar_search_query.trim().is_empty();
        if is_searching {
            let query_lower = self.sidebar_search_query.trim().to_lowercase();
            let matches_query = |s: &SessionListItem| {
                query_lower.is_empty()
                    || s.display_title().to_lowercase().contains(&query_lower)
                    || s.title.to_lowercase().contains(&query_lower)
            };
            let mut ids = Vec::new();
            for (index, session) in sessions.iter().enumerate() {
                if is_live_pinned(index) && matches_query(session) {
                    ids.push(session.id.clone());
                }
            }
            let grouped = group_indices_by_project(
                sessions.len(),
                |index| {
                    let session = &sessions[index];
                    projects
                        .iter()
                        .find(|project| project.matches_session(session))
                        .map(|project| project.id.clone())
                },
                timestamp,
                |id| {
                    projects
                        .iter()
                        .find(|project| project.id == id)
                        .map(|project| project.created_at)
                        .unwrap_or(i64::MIN)
                },
            );
            for (_, positions) in grouped {
                for idx in positions {
                    let session = &sessions[idx];
                    if !is_live_pinned(idx) && matches_query(session) {
                        ids.push(session.id.clone());
                    }
                }
            }
            for session in sessions.iter() {
                if session.settled_at.is_some()
                    && matches_query(session)
                    && !ids.contains(&session.id)
                {
                    ids.push(session.id.clone());
                }
            }
            return ids;
        }
        let mut ids = Vec::new();
        if !self.sidebar_sections.pinned && !self.sidebar_sections.workspaces {
            for (index, session) in sessions.iter().enumerate() {
                // Settled chats are hidden from the sidebar, so they take no
                // slot in the cmd+1-9 mapping either.
                if is_live_pinned(index) && session.settled_at.is_none() {
                    ids.push(session.id.clone());
                }
            }
        }
        let grouped = group_indices_by_project(
            sessions.len(),
            |index| {
                let session = &sessions[index];
                projects
                    .iter()
                    .find(|project| project.matches_session(session))
                    .map(|project| project.id.clone())
            },
            timestamp,
            |id| {
                projects
                    .iter()
                    .find(|project| project.id == id)
                    .map(|project| project.created_at)
                    .unwrap_or(i64::MIN)
            },
        );
        for (key, positions) in grouped {
            if self.sidebar_sections.workspaces {
                break;
            }
            let collapse_key = key.unwrap_or_else(|| "none".to_string());
            if self.sidebar_sections.projects.contains(&collapse_key) {
                continue;
            }
            for idx in positions {
                let session = &sessions[idx];
                if !is_live_pinned(idx) && session.settled_at.is_none() {
                    ids.push(session.id.clone());
                }
            }
        }
        ids
    }

    /// Browser-tab style jump within the active session's project (or within
    /// "No project"): 0..7 go to nth visible session, index 8 goes to the
    /// last one when there are more than nine. No-op when empty.
    pub fn select_session_by_visible_index(&mut self, index: usize, cx: &mut Context<Self>) {
        // Grouped the way the sidebar groups: the merged lists, where the same
        // repository on two servers is one project. Using each server's own
        // project list here split that group in two and skipped the other
        // server's chats.
        let (merged_sessions, merged_projects, _) = self.merged_sidebar_data();
        let project_of = |id: &str| -> Option<String> {
            merged_sessions
                .iter()
                .find(|s| s.id == id)
                .and_then(|session| {
                    merged_projects
                        .iter()
                        .find(|project| project.matches_session(session))
                        .map(|project| project.id.clone())
                })
        };
        let active_project = self.selected_session_id.as_deref().map(project_of);
        let mut ids = self.visible_session_ids();
        if let Some(active_project) = active_project {
            ids.retain(|id| project_of(id) == active_project);
        }
        if ids.is_empty() {
            return;
        }
        let target = if index == 8 && ids.len() > 9 {
            ids.last().cloned()
        } else {
            ids.get(index).cloned()
        };
        if let Some(id) = target {
            self.select_and_open_session(id, cx);
        }
    }

    pub fn load_session_messages(&mut self, session_id: String, cx: &mut Context<Self>) {
        let pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".to_string());
        self.load_session_messages_for_pane(pane_id, session_id, cx);
    }

    /// Fork the pane's session through one assistant message into a new idle
    /// chat sharing cwd/worktree, then open the fork in that pane. Allowed
    /// while the source is running: only finalized messages carry a
    /// server-assigned id, so the in-flight message simply has no fork
    /// button, and the fork sits idle until prompted.
    pub fn fork_session_for_pane(
        &mut self,
        pane_id: String,
        message_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.active_session_for_pane(&pane_id) else {
            return;
        };
        let fork_server = self
            .active_session_for_pane(&pane_id)
            .and_then(|id| self.env_id_for_session(&id));
        let client = self.client_for_pane(&pane_id);
        cx.spawn(async move |entity, cx| {
            match client.sessions.fork(&session_id, &message_id).await {
                Ok(header) => {
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                let new_id = header.id.clone();
                                this.add_session_to_server(
                                    fork_server.as_deref(),
                                    console_core::types::session::session_list_item_from_header(
                                        &header,
                                    ),
                                );
                                this.active_pane_id = Some(pane_id.clone());
                                this.select_and_open_session(new_id, cx);
                            });
                        }
                    });
                }
                Err(error) => {
                    let message = format!("Unable to fork session: {error}");
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.set_error_for_session(&session_id, message, cx)
                            });
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// The window just came to the front: the chat in the active pane is now in
    /// front of the user, so whatever finished while they were away is seen.
    ///
    /// Skipped for a chat already read: the event stream keeps headers current
    /// in the background too, and one that turns up unread later is reported
    /// when it lands.
    pub(crate) fn report_read_for_active_chat(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self
            .active_pane_id
            .as_deref()
            .and_then(|pane| self.active_session_for_pane(pane))
        else {
            return;
        };
        self.report_session_read(&session_id, cx);
    }

    /// Tell the server this chat was shown, which clears its unread dot (and a
    /// lingering needs-attention) on every device. The local header is cleared
    /// first so the dot does not linger until the next list refresh, and the
    /// call is skipped for a chat already read, so reopening a quiet chat
    /// costs no request. Best-effort: a failed report only means the dot
    /// clears on the next refresh instead.
    pub(crate) fn report_session_read(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let needs_report = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .is_some_and(console_core::types::notification::needs_read_report);
        if !needs_report {
            return;
        }
        let is_running = self.running_sessions.contains_key(session_id);
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.unread = false;
                if session.status == "needs_attention" && !is_running {
                    session.status = "done".to_string();
                }
            }
        });
        super::macos_notifications::clear_for_session(session_id);
        self.refresh_dock_badge();
        cx.notify();

        let client = self.client_for_session(session_id);
        let session_id = session_id.to_string();
        cx.spawn(async move |_entity, _cx| {
            if let Err(error) = client.sessions.mark_read(&session_id).await {
                log::warn!("mark read failed for {session_id}: {error}");
            }
        })
        .detach();
    }

    /// Report a read for a chat that just finished while on screen, after a
    /// short beat. The server writes the run's final status and its activity
    /// time slightly after the stream's end event, and a read that lands first
    /// would be overwritten by that activity and leave the chat unread.
    pub(crate) fn schedule_read_after_finish(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let session_id = session_id.to_string();
        cx.spawn(async move |entity, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        // Still the chat in front of the user, in a focused window.
                        let still_viewing = this.is_window_active
                            && this
                                .active_pane_id
                                .as_deref()
                                .and_then(|pane| this.active_session_for_pane(pane))
                                .as_deref()
                                == Some(session_id.as_str());
                        if still_viewing {
                            // The local header is stale: the list has not been
                            // refreshed since the run ended, so force the call.
                            this.force_session_read(&session_id, cx);
                        }
                    });
                }
            });
        })
        .detach();
    }

    /// Like [`Self::report_session_read`] but always calls the server: the
    /// local header may not know yet that the run just made the chat unread.
    pub(crate) fn force_session_read(&mut self, session_id: &str, cx: &mut Context<Self>) {
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.unread = false;
            }
        });
        super::macos_notifications::clear_for_session(session_id);
        self.refresh_dock_badge();
        cx.notify();
        let client = self.client_for_session(session_id);
        let session_id = session_id.to_string();
        cx.spawn(
            async move |entity, cx| match client.sessions.mark_read(&session_id).await {
                Ok(header) => {
                    cx.update(|cx| {
                        let Some(app) = entity.upgrade() else { return };
                        app.update(cx, |this, cx| {
                            let Some(env_id) = this.env_id_for_session(&session_id) else {
                                return;
                            };
                            match header {
                                Some(header) => this.upsert_session_header(&env_id, header, cx),
                                None => this.refresh_session_header(&env_id, &session_id, cx),
                            }
                        });
                    });
                }
                Err(error) => log::warn!("mark read failed for {session_id}: {error}"),
            },
        )
        .detach();
    }

    /// The row menu's read-state entry: clears an unread chat, or brings the
    /// dot back on a read one.
    pub(crate) fn toggle_session_read(&mut self, session_id: String, cx: &mut Context<Self>) {
        let unread = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .is_some_and(|session| session.unread);
        if unread {
            self.report_session_read(&session_id, cx);
        } else {
            self.mark_session_unread(session_id, cx);
        }
    }

    /// Make a read chat unread again ("Mark as unread" in the row menu). The
    /// dot appears at once; a server refusal (a running or settled chat)
    /// rolls it back and shows the reason.
    pub(crate) fn mark_session_unread(&mut self, session_id: String, cx: &mut Context<Self>) {
        let Some(already_unread) = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .map(|session| session.unread)
        else {
            return;
        };
        if already_unread {
            return;
        }
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.unread = true;
            }
        });
        self.refresh_dock_badge();
        cx.notify();

        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            if let Err(error) = client.sessions.mark_unread(&session_id).await {
                let message = format!("Unable to mark as unread: {error}");
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.update_sessions(|sessions| {
                                if let Some(session) =
                                    sessions.iter_mut().find(|session| session.id == session_id)
                                {
                                    session.unread = false;
                                }
                            });
                            this.refresh_dock_badge();
                            this.set_error_for_session(&session_id, message, cx)
                        });
                    }
                });
            }
        })
        .detach();
    }

    /// Load a chat into one pane without replacing another pane's transcript.
    /// Uses tail pagination (limit 50) for fast initial paint; older pages
    /// auto-chain while the user holds at the top so the first prompt is
    /// reachable even for >100-msg sessions.
    pub fn load_session_messages_for_pane(
        &mut self,
        pane_id: String,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        self.report_session_read(&session_id, cx);
        // Reloading the chat this pane already shows replaces its turns in
        // place below; a loading skeleton here would only flash the pane blank.
        let already_shown = self.active_session_for_pane(&pane_id).as_deref()
            == Some(session_id.as_str())
            && self.transcript_for_pane(&pane_id).read(cx).turn_count() > 0;
        if !already_shown {
            self.ensure_transcript_for_pane(&pane_id, cx)
                .update(cx, |t, cx| {
                    t.set_loading(true, cx);
                });
        }
        // Turns whether the reply below has already been applied, so a saved copy
        // read from disk late never covers it.
        let fresh_landed = Rc::new(std::cell::Cell::new(false));
        self.paint_saved_chat(&pane_id, &session_id, fresh_landed.clone(), cx);
        // Nothing says which server owns this chat yet. Restored desks and
        // linked chats are named before any server has listed them, and asking
        // "the server in front" would fetch a chat that lives elsewhere and get
        // a 404. Stay loading and resume as soon as the owner is known.
        let Some(client) = self.maybe_client_for_session(&session_id) else {
            self.pending_chat_loads
                .insert((pane_id.clone(), session_id.clone()));
            return;
        };
        self.pending_chat_loads
            .remove(&(pane_id.clone(), session_id.clone()));
        // Bind this chat's media fetches to its server before a single row is
        // rendered: the header binding below lands only after the reply, so a
        // restored transcript painted meanwhile fetched from whichever server
        // was in front.
        console_ui::chat::set_session_image_client(&session_id, &client);
        console_ui::chat::set_session_html_client(&session_id, &client);
        let saved_position = self.transcript_scroll_positions.get(&session_id).cloned();
        let run_token = self.current_run_token_for_session(&session_id);
        let env_id = self.env_id_for_session(&session_id);
        cx.spawn(async move |entity, cx| {
            // One round-trip carries the header, first message page and the
            // rest of the chat's state, so the transcript is measured once.
            let saved = match env_id {
                Some(env_id) => {
                    let wanted = session_id.clone();
                    cx.background_executor()
                        .spawn(
                            async move { crate::persistence::cache::chat_body(&env_id, &wanted) },
                        )
                        .await
                }
                None => None,
            };
            let bootstrap = client.sessions.get_bootstrap(&session_id, saved).await;
            match bootstrap {
                Ok((bootstrap, body)) => {
                    let detail = bootstrap.detail;
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                // Ignore a slower response after this pane has
                                // switched to another active tab.
                                if this.active_session_for_pane(&pane_id).as_deref()
                                    != Some(session_id.as_str())
                                {
                                    return;
                                }
                                fresh_landed.set(true);
                                if let Some(body) = body
                                    && let Some(env_id) = this.env_id_for_session(&session_id)
                                {
                                    crate::persistence::cache::save_chat(
                                        &env_id,
                                        &session_id,
                                        body,
                                    );
                                }
                                this.chat_load_retried.remove(&session_id);
                                // With a copy of this chat already on screen, the
                                // row the user has scrolled to wins over the
                                // remembered one. Read before the header below
                                // names this chat as the one shown.
                                let already_painted = {
                                    let transcript = this.ensure_transcript_for_pane(&pane_id, cx);
                                    let transcript = transcript.read(cx);
                                    transcript.turn_count() > 0
                                        && transcript.session_id().as_deref()
                                            == Some(session_id.as_str())
                                };
                                this.apply_session_header_for_pane(&pane_id, &detail.header, cx);
                                let composer = this.composer_for_pane(&pane_id);
                                let transcript = this.ensure_transcript_for_pane(&pane_id, cx);
                                let running_started_at = this
                                    .is_session_running(&session_id)
                                    .then(|| this.running_sessions.get(&session_id).copied())
                                    .flatten();
                                // A prompt sent from here since the request
                                // left is not in this page yet.
                                let sent_meanwhile = running_started_at.is_some()
                                    && this.current_run_token_for_session(&session_id) != run_token;
                                // One that was sent and finished since is not
                                // in it either.
                                let ran_meanwhile = running_started_at.is_none()
                                    && this.current_run_token_for_session(&session_id) != run_token;

                                composer.update(cx, |input, cx| {
                                    input
                                        .set_prompt_history(user_prompt_history(&detail.turns), cx);
                                });
                                this.wire_transcript_paging(&pane_id, &transcript, cx);
                                transcript.update(cx, |t, cx| {
                                    t.set_session_changes(Rc::from(bootstrap.changes), cx);
                                    t.set_file_change_summary(
                                        bootstrap.file_change_summary.clone(),
                                        cx,
                                    );
                                    t.set_pagination(detail.has_more, detail.next_cursor);
                                    if sent_meanwhile {
                                        t.replace_history_before_live_turn(detail.turns, cx);
                                        return;
                                    }
                                    t.set_turns(detail.turns, cx);
                                    if let Some(started_at) = running_started_at {
                                        t.resume_streaming(started_at, cx);
                                    }
                                    if !already_painted && let Some(position) = saved_position {
                                        t.restore_scroll_anchor(
                                            position.message_id.as_deref(),
                                            position.row_index,
                                            position.offset_in_row,
                                            position.at_tail,
                                            cx,
                                        );
                                    }
                                });
                                this.set_pagination_for_session(
                                    &session_id,
                                    crate::state::pagination::SessionPaginationState {
                                        has_more: detail.has_more,
                                        next_cursor: detail.next_cursor,
                                        changes_partial: bootstrap.changes_partial,
                                    },
                                    cx,
                                );

                                // A run already streaming into another pane (the
                                // chat was re-homed by a desk switch, or opened
                                // elsewhere) must be re-attached here, or this
                                // pane keeps showing a snapshot while the run
                                // paints into a transcript nobody renders.
                                let run_bound_elsewhere = this.is_session_running(&session_id)
                                    && this
                                        .run_attached_pane(&session_id)
                                        .is_some_and(|pane| pane != pane_id.as_str());
                                if run_bound_elsewhere {
                                    // Dropping the running flag ends the old
                                    // stream; the attach below supersedes it.
                                    this.set_session_running(&session_id, None);
                                }
                                if detail.header.status == "working"
                                    && (!this.is_session_running(&session_id)
                                        || run_bound_elsewhere)
                                {
                                    this.attach_session_run_for_pane(
                                        pane_id.clone(),
                                        session_id.clone(),
                                        None,
                                        cx,
                                    );
                                }

                                // The bootstrap carries suggestions, queue,
                                // shells and draft alongside the transcript, all
                                // under the stale guard above.
                                this.set_suggestions(&session_id, bootstrap.suggestions, cx);
                                this.apply_background_work(
                                    session_id.clone(),
                                    bootstrap.background_work,
                                    cx,
                                );
                                this.set_queue_from_server(&session_id, bootstrap.queued_prompts);
                                this.adopt_bootstrap_draft(bootstrap.draft, cx);
                                if let Some(q) = bootstrap
                                    .pending_questions
                                    .iter()
                                    .find(|q| !this.answered_question_ids.contains(&q.request_id))
                                {
                                    this.set_pending_question_for_session(
                                        &session_id,
                                        Some(console_core::AskQuestionRequest::from_proto(q)),
                                    );
                                }
                                if ran_meanwhile {
                                    this.refresh_open_session_transcript(&session_id, cx);
                                }

                                cx.notify();
                            });
                        }
                    });
                }
                Err(error) => {
                    let message = format!("Unable to load session: {error}");
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                if this.active_session_for_pane(&pane_id).as_deref()
                                    == Some(session_id.as_str())
                                {
                                    this.ensure_transcript_for_pane(&pane_id, cx).update(
                                        cx,
                                        |t, cx| {
                                            t.set_loading(false, cx);
                                        },
                                    );
                                }
                                this.set_error_for_session(&session_id, message, cx)
                            });
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Let a transcript ask for older pages, the prompt list and prompt jumps.
    fn wire_transcript_paging(
        &mut self,
        pane_id: &str,
        transcript: &gpui::Entity<console_ui::TranscriptView>,
        cx: &mut Context<Self>,
    ) {
        let app = cx.entity().downgrade();
        let pane_id = pane_id.to_string();
        transcript.update(cx, |t, _| {
            let app_for_older = app.clone();
            let pane_for_older = pane_id.clone();
            t.set_on_load_older(move |_window, cx| {
                if let Some(app) = app_for_older.upgrade() {
                    app.update(cx, |this, cx| {
                        this.load_older_messages_for_pane(pane_for_older.clone(), cx);
                    });
                }
            });
            let app_for_prompts = app.clone();
            let pane_for_prompts = pane_id.clone();
            t.set_on_request_prompts(move |_window, cx| {
                if let Some(app) = app_for_prompts.upgrade() {
                    app.update(cx, |this, cx| {
                        this.load_prompts_for_pane(pane_for_prompts.clone(), cx);
                    });
                }
            });
            t.set_on_jump_to_prompt(move |from_end, _window, cx| {
                if let Some(app) = app.upgrade() {
                    app.update(cx, |this, cx| {
                        this.jump_to_prompt_for_pane(pane_id.clone(), from_end, cx);
                    });
                }
            });
        });
    }

    /// Fill an empty pane with the copy of the chat saved last time while the
    /// fresh one is on its way. Only what is safe to show stale: never a
    /// running state, a pending question, a queued prompt or a draft.
    fn paint_saved_chat(
        &mut self,
        pane_id: &str,
        session_id: &str,
        fresh_landed: Rc<std::cell::Cell<bool>>,
        cx: &mut Context<Self>,
    ) {
        if self.is_session_running(session_id) {
            return;
        }
        let Some(env_id) = self.env_id_for_session(session_id) else {
            return;
        };
        let pane_id = pane_id.to_string();
        let session_id = session_id.to_string();
        let saved_position = self.transcript_scroll_positions.get(&session_id).cloned();
        cx.spawn(async move |entity, cx| {
            let wanted = session_id.clone();
            let saved = cx
                .background_executor()
                .spawn(async move { crate::persistence::cache::load_chat(&env_id, &wanted) })
                .await;
            let Some(saved) = saved else { return };
            cx.update(|cx| {
                let Some(app) = entity.upgrade() else { return };
                app.update(cx, |this, cx| {
                    let transcript = this.ensure_transcript_for_pane(&pane_id, cx);
                    let already_painted = {
                        let transcript = transcript.read(cx);
                        transcript.turn_count() > 0
                            && transcript.session_id().as_deref() == Some(session_id.as_str())
                    };
                    if fresh_landed.get()
                        || already_painted
                        || this.is_session_running(&session_id)
                        || this.active_session_for_pane(&pane_id).as_deref()
                            != Some(session_id.as_str())
                    {
                        return;
                    }
                    let detail = saved.detail;
                    let history = user_prompt_history(&detail.turns);
                    this.composer_for_pane(&pane_id)
                        .update(cx, |input, cx| input.set_prompt_history(history, cx));
                    let cwd = (!detail.header.cwd.is_empty()).then(|| detail.header.cwd.clone());
                    transcript.update(cx, |t, cx| {
                        t.set_session_id(Some(session_id.clone()));
                        t.set_session_cwd(cwd);
                        t.set_session_changes(Rc::from(saved.changes), cx);
                        t.set_file_change_summary(saved.file_change_summary, cx);
                        t.set_turns(detail.turns, cx);
                        // The saved cursor may be old; older pages wait for the
                        // fresh one.
                        t.set_pagination(false, None);
                        if let Some(position) = saved_position {
                            t.restore_scroll_anchor(
                                position.message_id.as_deref(),
                                position.row_index,
                                position.offset_in_row,
                                position.at_tail,
                                cx,
                            );
                        }
                    });
                    cx.notify();
                });
            });
        })
        .detach();
    }
}
