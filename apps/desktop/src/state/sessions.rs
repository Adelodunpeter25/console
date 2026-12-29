//! Session bookkeeping: applying a loaded session's header to the UI,
//! persisting settings changes, answering agent questions, and loading a
//! session's messages into the transcript.

use std::rc::Rc;

use console_core::{
    ApprovalMode, ProjectInfoExt, SelectedModel, SessionHeader, SessionHeaderExt, SessionListItem,
    UpdateSessionDto,
};
use console_ui::utils::group_indices_by_project;
use gpui::Context;

use super::ConsoleDesktopApp;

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
        // Every chat on screen that this fresh list calls unread, not only the
        // active pane's: a split pane is just as visible on a return.
        let shown: std::collections::HashSet<String> = self
            .workspace_root
            .leaves()
            .into_iter()
            .filter_map(|leaf| self.active_session_for_pane(&leaf.id))
            .collect();
        let read_shown: Vec<String> = if self.is_window_active {
            sessions
                .iter()
                .filter(|s| s.unread && shown.contains(&s.id))
                .map(|s| s.id.clone())
                .collect()
        } else {
            Vec::new()
        };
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
        for session_id in read_shown {
            // The refresh this triggers returns the chat read, so it ends there.
            self.force_session_read(&session_id, cx);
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
                        if this.answered_servers.contains(&env_id)
                            || !crate::persistence::cache::shows_saved_copies()
                        {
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

        // A fresh header landing for a chat this pane shows, in a focused
        // window, is the user seeing its latest state: report from the header
        // itself, never the local list it just replaced. MarkRead does not
        // bump updated_at, so the read header this triggers cannot loop.
        if self.is_window_active
            && header.unread
            && header.status != "working"
            && self.active_session_for_pane(pane_id).as_deref() == Some(header.id.as_str())
        {
            self.force_session_read(&header.id, cx);
        }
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
}
