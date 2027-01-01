//! Loading a chat's transcript into a pane, first from the saved copy and then from the server.

use std::rc::Rc;

use gpui::Context;

use super::ConsoleDesktopApp;
use super::user_prompt_history;

impl ConsoleDesktopApp {
    pub fn load_session_messages(&mut self, session_id: String, cx: &mut Context<Self>) {
        let pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".to_string());
        self.load_session_messages_for_pane(pane_id, session_id, cx);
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
        let server = env_id
            .clone()
            .and_then(|id| self.env_url(&id).map(|url| (id, url)));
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
            let mut bootstrap = client
                .sessions
                .get_bootstrap(&session_id, saved.clone())
                .await;
            // After a sleep the token may have ended and the old socket died;
            // both are fixed by the time a second try goes out.
            if let Err(error) = &bootstrap
                && let Some((env_id, url)) = &server
                && matches!(
                    console_core::connections::classify_failure(error),
                    console_core::connections::FailureKind::Unreachable
                        | console_core::connections::FailureKind::Unauthorized
                )
            {
                console_core::utils::sync_log::note(format!(
                    "chat {session_id}: open failed ({error:#}); renewing sign-in and retrying"
                ));
                if let Some(token) = super::account::token_for_env(env_id, url).await {
                    client.set_auth_token(Some(token)).await;
                }
                bootstrap = client.sessions.get_bootstrap(&session_id, saved).await;
            }
            match bootstrap {
                Ok((bootstrap, body)) => {
                    let (bootstrap, preparsed, history) = cx
                        .background_executor()
                        .spawn(async move {
                            let preparsed =
                                console_ui::PreparsedTurns::parse(&bootstrap.detail.turns);
                            let history = user_prompt_history(&bootstrap.detail.turns);
                            (bootstrap, preparsed, history)
                        })
                        .await;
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
                                    input.set_prompt_history(history, cx);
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
                                    t.set_turns_preparsed(detail.turns, preparsed, cx);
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
                                this.suggestions_from_bootstrap.insert(session_id.clone());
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
                    console_core::utils::sync_log::note(format!(
                        "chat {session_id}: open failed: {error:#}"
                    ));
                    let message = format!("Unable to load session: {error:#}");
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
        if self.is_session_running(session_id) || !crate::persistence::cache::shows_saved_copies() {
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
                .spawn(async move {
                    let saved = crate::persistence::cache::load_chat(&env_id, &wanted)?;
                    let preparsed = console_ui::PreparsedTurns::parse(&saved.detail.turns);
                    let history = user_prompt_history(&saved.detail.turns);
                    Some((saved, preparsed, history))
                })
                .await;
            let Some((saved, preparsed, history)) = saved else {
                return;
            };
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
                    this.composer_for_pane(&pane_id)
                        .update(cx, |input, cx| input.set_prompt_history(history, cx));
                    let cwd = (!detail.header.cwd.is_empty()).then(|| detail.header.cwd.clone());
                    transcript.update(cx, |t, cx| {
                        t.set_session_id(Some(session_id.clone()));
                        t.set_session_cwd(cwd);
                        t.set_session_changes(Rc::from(saved.changes), cx);
                        t.set_file_change_summary(saved.file_change_summary, cx);
                        t.set_turns_preparsed(detail.turns, preparsed, cx);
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
