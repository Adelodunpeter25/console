//! Prompt submission and the streaming agent run: pushing the optimistic
//! user message, resolving/creating the session, consuming the SSE event
//! stream into the transcript, and settling canonical state afterwards.

use std::time::Duration;

use console_core::services::{ChatEventStream, RunStreamItem};
use console_core::{
    AgentMessage, AgentSessionEvent, ConsoleClient, ImageAttachment, RunPromptDto,
    SessionDetailResponse, SessionPageOptions, http_status, never_sent, reply_was_lost,
};
use futures_util::StreamExt;
use gpui::{AsyncApp, Context, WeakEntity};

use super::ConsoleDesktopApp;
use super::attachments::await_image_uploads;
use super::event_bus::retry_delay;
use super::user_prompt_history;
use console_core::model::ThinkingLevel;

/// Tries at one prompt before it goes back into the composer.
pub(super) const SEND_ATTEMPTS: u32 = 5;

/// One client's hold on a run: the chat, the pane it paints into, and the
/// token that changes once another attach takes the run over.
struct RunFollow {
    session_id: String,
    pane_id: String,
    token: u64,
    started_at: i64,
}

enum RunStep {
    Continue,
    /// The server cannot replay what this client missed.
    Reset,
    /// The run ended, was stopped, or belongs to a newer attach.
    Stop,
}

pub(super) fn send_retry_delay(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.min(3))
}

fn new_client_message_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    // A fresh RandomState is randomly seeded, so two devices cannot collide.
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    format!(
        "desktop-{:x}-{random:016x}",
        chrono::Utc::now().timestamp_micros()
    )
}

/// Whether a prompt whose request failed may be sent again without the risk of
/// running it twice.
pub(super) async fn resend_allowed(
    client: &ConsoleClient,
    error: &anyhow::Error,
    cx: &AsyncApp,
) -> bool {
    if never_sent(error) {
        return true;
    }
    if !reply_was_lost(error) {
        return false;
    }
    for wait_secs in [0u64, 2, 4, 8] {
        cx.background_executor()
            .timer(Duration::from_secs(wait_secs))
            .await;
        if let Ok(supported) = client.runs.supports_resend().await {
            return supported;
        }
    }
    false
}

fn same_prompt(a: &RunPromptDto, b: &RunPromptDto) -> bool {
    let pictures = |dto: &RunPromptDto| -> Vec<String> {
        dto.attachments
            .iter()
            .flatten()
            .map(|item| item.data.clone())
            .collect()
    };
    a.prompt == b.prompt
        && a.context_files == b.context_files
        && a.annotations.as_ref().map(Vec::len) == b.annotations.as_ref().map(Vec::len)
        && pictures(a) == pictures(b)
}

/// One run start. A composer submit and sending a queued prompt now share
/// the same implementation; the queued path keeps the composer's freshly
/// typed draft, does not re-record the prompt into recall history (that
/// happened when it was queued), and its staged choices beat the pane's
/// current ones.
struct PromptStart {
    prompt: String,
    attachments: Vec<ImageAttachment>,
    annotations: Vec<console_core::BrowserElementAnnotation>,
    context_files: Vec<String>,
    model_id: Option<String>,
    provider: Option<String>,
    approval_mode: Option<String>,
    thinking_level: Option<ThinkingLevel>,
    keep_draft: bool,
}

impl ConsoleDesktopApp {
    /// Publish streaming transcript changes at a bounded cadence instead of
    /// repainting once per provider chunk. The underlying transcript state is
    /// still updated immediately; only the UI notification is coalesced.
    fn schedule_stream_render(&mut self, pane_id: String, cx: &mut Context<Self>) {
        const STREAM_RENDER_INTERVAL: Duration = Duration::from_millis(33);

        if self.stream_render_pending_for_pane(&pane_id) {
            return;
        }
        self.set_stream_render_pending_for_pane(&pane_id, true);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(STREAM_RENDER_INTERVAL).await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.set_stream_render_pending_for_pane(&pane_id, false);
                        this.transcript_for_pane(&pane_id)
                            .update(cx, |transcript, cx| {
                                transcript.flush_stream_render(cx);
                            });
                    });
                }
            });
        })
        .detach();
    }

    /// The id that names this prompt on every resend. A prompt put back into
    /// the composer after a failure and sent again unchanged keeps its first
    /// id, in case the server did take it.
    pub(super) fn client_message_id_for(&mut self, session_id: &str, dto: &RunPromptDto) -> String {
        self.unsent_prompts
            .remove(session_id)
            .filter(|unsent| same_prompt(unsent, dto))
            .and_then(|unsent| unsent.client_message_id)
            .unwrap_or_else(new_client_message_id)
    }

    /// Put a prompt the server never confirmed back into the chat's composer,
    /// pictures and files included. False when the composer holds something
    /// newer, which is left alone.
    pub(super) fn restore_unsent_prompt(
        &mut self,
        pane_id: &str,
        session_id: &str,
        dto: RunPromptDto,
        cx: &mut Context<Self>,
    ) -> bool {
        let prompt = dto.prompt.clone();
        let context_files = dto.context_files.clone().unwrap_or_default();
        let attachments = dto.attachments.clone().unwrap_or_default();
        let annotations = dto.annotations.clone().unwrap_or_default();
        self.unsent_prompts.insert(session_id.to_string(), dto);
        if self.active_session_for_pane(pane_id).as_deref() == Some(session_id) {
            let composer = self.composer_for_pane(pane_id);
            if !composer.read(cx).content().trim().is_empty()
                || !self.attachments_for_pane(pane_id).is_empty()
                || !self.annotations_for_pane(pane_id).is_empty()
            {
                return false;
            }
            composer.update(cx, |input, cx| {
                input.set_content_with_context_files(prompt, context_files, cx);
            });
            self.set_attachments_for_pane(pane_id, attachments);
            self.set_annotations_for_pane(pane_id, annotations);
            self.save_pane_draft(pane_id, cx);
            return true;
        }
        // The chat is off screen: its draft is what the composer opens with.
        if self.drafts.contains_key(session_id) {
            return false;
        }
        self.save_draft_for_session_with_context(
            Some(session_id),
            &prompt,
            &[],
            &context_files,
            &attachments,
            &annotations,
            cx,
        );
        self.schedule_draft_push(session_id.to_string(), cx);
        true
    }

    /// Stays on screen until the next send: a message that did not go out must
    /// not be something the user can miss.
    pub(super) fn set_unsent_error(
        &mut self,
        session_id: &str,
        error: &anyhow::Error,
        restored: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(moved) = console_core::services::chat_lock_text(error) {
            if let Some(env_id) = self.env_id_for_session(session_id) {
                self.refresh_chat_moves(&env_id, cx);
            }
            self.set_error_for_session(session_id, moved, cx);
            return;
        }
        let message = if restored {
            format!("Message not sent. It is back in the message box. ({error})")
        } else {
            format!("Message not sent. ({error})")
        };
        self.set_persistent_error_for_session(session_id, message, cx);
    }

    /// Composer submit (Enter): a normal turn. See `start_prompt_run` for
    /// the variants a queued prompt's send-now takes.
    pub fn submit_prompt_with_context(
        &mut self,
        prompt: String,
        attachments: Vec<ImageAttachment>,
        annotations: Vec<console_core::BrowserElementAnnotation>,
        context_files: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.start_prompt_run(
            PromptStart {
                prompt,
                attachments,
                annotations,
                context_files,
                model_id: None,
                provider: None,
                approval_mode: None,
                thinking_level: None,
                keep_draft: false,
            },
            cx,
        );
    }

    /// A suggestion chip click: a normal turn that leaves whatever the user
    /// has typed, attached, or annotated in the composer untouched.
    pub fn submit_suggestion(&mut self, prompt: String, cx: &mut Context<Self>) {
        self.start_prompt_run(
            PromptStart {
                prompt,
                attachments: Vec::new(),
                annotations: Vec::new(),
                context_files: Vec::new(),
                model_id: None,
                provider: None,
                approval_mode: None,
                thinking_level: None,
                keep_draft: true,
            },
            cx,
        );
    }

    fn start_prompt_run(&mut self, start: PromptStart, cx: &mut Context<Self>) {
        if start.prompt.trim().is_empty() {
            return;
        }
        let PromptStart {
            prompt,
            attachments,
            annotations,
            context_files,
            model_id: queued_model_id,
            provider: queued_provider,
            approval_mode: queued_approval_mode,
            thinking_level: queued_thinking,
            keep_draft,
        } = start;
        let run_pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".to_string());
        self.clear_error_for_pane(&run_pane_id, cx);
        // A prompt is only ever sent into a chat that already exists. New chats
        // are made in the floating composer, never from the docked one.
        if self.active_session_for_pane(&run_pane_id).is_none() {
            return;
        }
        let active_session = self.active_session_for_pane(&run_pane_id);
        // Chips belong to the finished turn: drop them as soon as the next
        // prompt is sent rather than waiting for the server's sessionStart.
        if let Some(sid) = &active_session {
            self.clear_suggestions(sid, cx);
        }
        if !keep_draft {
            self.clear_draft_for_session(active_session.as_deref(), cx);
            if let Some(ref sid) = active_session {
                self.revoke_sidebar_draft(sid);
            }
            self.composer_for_pane(&run_pane_id)
                .update(cx, |input, cx| {
                    input.record_prompt_history(prompt.clone(), context_files.clone(), None, cx);
                });
        }

        let approval_mode = Some(
            queued_approval_mode
                .unwrap_or_else(|| self.pane_approval_mode(&run_pane_id).value().to_string()),
        );
        let user_msg = AgentMessage::User {
            id: None,
            content: prompt.clone(),
            attachments: if attachments.is_empty() {
                None
            } else {
                Some(attachments.clone())
            },
            context_files: if context_files.is_empty() {
                None
            } else {
                Some(context_files.clone())
            },
            annotations: if annotations.is_empty() {
                None
            } else {
                Some(annotations.clone())
            },
            created_at: Some(chrono::Utc::now().timestamp()),
            approval_mode: approval_mode.clone(),
            source: None,
            source_provider: None,
            display_text: None,
            mentions: Vec::new(),
        };
        self.transcript_for_pane(&run_pane_id).update(cx, |t, cx| {
            t.push_message(user_msg.clone(), cx);
            t.begin_streaming(cx);
        });

        // The queued prompt's staged choices win over the pane's current
        // ones, so a card the user queued with a different model still runs
        // the way it was queued.
        let selected_model = self.pane_selected_model(&run_pane_id);
        let model_id =
            queued_model_id.or_else(|| selected_model.as_ref().map(|m| m.model_id.clone()));
        let provider =
            queued_provider.or_else(|| selected_model.as_ref().map(|m| m.provider.clone()));
        let thinking_level = queued_thinking.or_else(|| self.pane_thinking_level(&run_pane_id));
        let Some(active_sid) = self.active_session_for_pane(&run_pane_id) else {
            return;
        };
        let client = self.client_for_pane(&run_pane_id);
        let transport = self.transport;

        if !keep_draft {
            self.composer_for_pane(&run_pane_id)
                .update(cx, |input, cx| {
                    input.clear(cx);
                });
            self.set_attachments_for_pane(&run_pane_id, Vec::new());
            self.set_annotations_for_pane(&run_pane_id, Vec::new());
        }
        // Capture the run's start time once. Running state is keyed by session
        // id so it stays attached to the owning chat across pane switches.
        let run_started_at = chrono::Utc::now().timestamp();
        let initial_run_token = {
            let sid = &active_sid;
            self.update_sessions(|sessions| {
                if let Some(session) = sessions.iter_mut().find(|s| &s.id == sid) {
                    session.settled_at = None;
                }
            });
            self.set_session_running(sid, Some(run_started_at));
            // A fresh run's hub numbers its frames from one; a cursor left by
            // the previous run would resume past every new frame.
            self.run_last_seq.remove(sid);
            self.session_run_panes
                .insert(sid.clone(), run_pane_id.clone());
            self.next_run_token_for_session(sid)
        };
        cx.notify();

        let mut run_dto = RunPromptDto {
            prompt,
            context_files: if context_files.is_empty() {
                None
            } else {
                Some(context_files)
            },
            model_id,
            provider,
            approval_mode,
            thinking_level,
            attachments: if attachments.is_empty() {
                None
            } else {
                Some(attachments)
            },
            annotations: if annotations.is_empty() {
                None
            } else {
                Some(annotations)
            },
            client_message_id: None,
        };
        run_dto.client_message_id = Some(self.client_message_id_for(&active_sid, &run_dto));
        let uploads = self.claim_image_uploads(&active_sid, run_dto.attachments.as_deref());
        // The session that owns this run. All run-derived state is keyed by
        // this id so a pane switching to another chat never receives this
        // run's streamed text, working status, permissions, questions, todos,
        // or notices.
        let run = RunFollow {
            session_id: active_sid,
            pane_id: run_pane_id,
            token: initial_run_token,
            started_at: run_started_at,
        };

        cx.spawn(async move |entity, cx| {
            let mut client = client;
            if let Some(attachments) = run_dto.attachments.as_mut() {
                await_image_uploads(&entity, &run.session_id, uploads, attachments, cx).await;
            }
            let mut attempt = 0;
            let stream = loop {
                let error = if !owns_run(&entity, &run, cx) {
                    anyhow::anyhow!("stopped before it was sent")
                } else {
                    match transport
                        .start_run(&client, &run.session_id, &run_dto)
                        .await
                    {
                        Ok(stream) => break stream,
                        // A 409 is always another prompt's run: a server that
                        // already took this one answers a resend with its stream.
                        Err(error) => error,
                    }
                };
                attempt += 1;
                if attempt < SEND_ATTEMPTS
                    && owns_run(&entity, &run, cx)
                    && resend_allowed(&client, &error, cx).await
                {
                    cx.background_executor()
                        .timer(send_retry_delay(attempt))
                        .await;
                    // The server may answer at another address by now.
                    if let Some(current) = run_client(&entity, &run, cx) {
                        client = current;
                    }
                    continue;
                }
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.abandon_unsent_run(&run, run_dto, keep_draft, &error, cx)
                        });
                    }
                });
                return;
            };
            follow_run(&entity, &run, Some(stream), false, cx).await;
            settle_followed_run(&entity, &run, cx).await;
        })
        .detach();
    }

    /// The prompt never reached the server: take the bubble down and hand the
    /// text back.
    fn abandon_unsent_run(
        &mut self,
        run: &RunFollow,
        dto: RunPromptDto,
        keep_draft: bool,
        error: &anyhow::Error,
        cx: &mut Context<Self>,
    ) {
        let superseded = self.current_run_token_for_session(&run.session_id) != run.token;
        if !superseded {
            self.set_session_running(&run.session_id, None);
        }
        let prompt = dto.prompt.clone();
        let restored =
            !keep_draft && self.restore_unsent_prompt(&run.pane_id, &run.session_id, dto, cx);
        if !superseded
            && self.active_session_for_pane(&run.pane_id).as_deref()
                == Some(run.session_id.as_str())
        {
            self.transcript_for_pane(&run.pane_id).update(cx, |t, cx| {
                t.finish_streaming(cx);
                // With nowhere to put the text back, the bubble keeps it.
                if restored || keep_draft {
                    t.remove_unsent_message(&prompt, cx);
                }
            });
        }
        self.set_unsent_error(&run.session_id, error, restored, cx);
    }

    fn owns_run(&self, run: &RunFollow) -> bool {
        self.is_session_running(&run.session_id)
            && self.current_run_token_for_session(&run.session_id) == run.token
    }

    fn pane_shows_run(&self, run: &RunFollow) -> bool {
        self.active_session_for_pane(&run.pane_id).as_deref() == Some(run.session_id.as_str())
    }

    /// Apply one frame of the run stream.
    fn apply_run_item(
        &mut self,
        run: &RunFollow,
        item: RunStreamItem,
        cx: &mut Context<Self>,
    ) -> RunStep {
        if !self.owns_run(run) {
            return RunStep::Stop;
        }
        match &item.event {
            AgentSessionEvent::StreamReset => {
                self.run_last_seq.remove(&run.session_id);
                return RunStep::Reset;
            }
            // The run ended between the server's check and the subscription.
            AgentSessionEvent::Error { error }
                if error.message.starts_with("Run already settled") =>
            {
                return RunStep::Stop;
            }
            _ => {}
        }
        if let Some(seq) = item.seq {
            self.run_last_seq.insert(run.session_id.clone(), seq);
        }
        let event = item.event;
        // The pane's transcript is a single entity reused across chats loaded
        // into that pane. Only paint it when the pane is still showing the
        // session that owns this run; otherwise the streamed text would leak
        // onto whichever chat the user switched to. Session-keyed state
        // (permissions, questions, todos, notices) is still recorded
        // unconditionally so it survives the switch and resurfaces when the
        // user returns to this chat.
        let pane_shows_run = self.pane_shows_run(run);
        let defer_render = matches!(
            &event,
            AgentSessionEvent::ModelStreamPart { part }
                if matches!(
                    part.part,
                    Some(
                        console_core::ModelStreamPartKind::Text(_)
                            | console_core::ModelStreamPartKind::Thinking(_)
                    )
                )
        );
        self.process_agent_event(&run.session_id, &run.pane_id, event, cx);
        if defer_render && pane_shows_run {
            self.schedule_stream_render(run.pane_id.clone(), cx);
        } else {
            cx.notify();
        }
        if self.owns_run(run) {
            RunStep::Continue
        } else {
            RunStep::Stop
        }
    }

    /// Reload the transcript under a run that is still going, after frames
    /// were lost.
    fn reload_running_transcript(
        &mut self,
        run: &RunFollow,
        detail: SessionDetailResponse,
        cx: &mut Context<Self>,
    ) {
        if !self.owns_run(run) || !self.pane_shows_run(run) {
            return;
        }
        let started_at = self
            .running_sessions
            .get(&run.session_id)
            .copied()
            .unwrap_or(run.started_at);
        self.transcript_for_pane(&run.pane_id).update(cx, |t, cx| {
            t.set_turns(detail.turns, cx);
            t.set_pagination(detail.has_more, detail.next_cursor);
            t.resume_streaming(started_at, cx);
        });
        let changes_partial = self
            .pagination_for_session(&run.session_id)
            .is_some_and(|page| page.changes_partial);
        self.set_pagination_for_session(
            &run.session_id,
            super::pagination::SessionPaginationState {
                has_more: detail.has_more,
                next_cursor: detail.next_cursor,
                changes_partial,
            },
            cx,
        );
        cx.notify();
    }

    /// Settle the chat's state now that the server is done with the run. True
    /// when the newest turn alone does not line up with what is on screen and
    /// the page has to be fetched.
    fn settle_run(
        &mut self,
        run: &RunFollow,
        detail: SessionDetailResponse,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.current_run_token_for_session(&run.session_id) != run.token {
            return false;
        }
        let shown = self.pane_shows_run(run);
        if detail.header.status == "working" {
            let started_at = self
                .running_sessions
                .get(&run.session_id)
                .copied()
                .unwrap_or(run.started_at);
            self.set_session_running(&run.session_id, Some(started_at));
            self.set_error_for_session(
                &run.session_id,
                "The server is still completing this run. Use Stop before sending another prompt.",
                cx,
            );
            if shown {
                self.transcript_for_pane(&run.pane_id).update(cx, |t, cx| {
                    t.resume_streaming(started_at, cx);
                });
            }
            cx.notify();
            return false;
        }
        self.run_last_seq.remove(&run.session_id);
        self.set_session_running(&run.session_id, None);
        if let Some(env_id) = self.env_id_for_session(&run.session_id) {
            self.upsert_session_header(&env_id, detail.header, cx);
        }
        self.maybe_fetch_usage(&run.session_id, cx);
        let mut reload = false;
        if shown {
            let transcript = self.transcript_for_pane(&run.pane_id);
            transcript.update(cx, |t, cx| {
                reload = !t.adopt_settled_turn(detail.turns, cx);
                t.finish_streaming(cx);
            });
            self.settled_turns_landed(run, cx);
        }
        cx.notify();
        reload
    }

    /// The page behind a run whose newest turn did not line up.
    fn apply_settled_page(
        &mut self,
        run: &RunFollow,
        detail: SessionDetailResponse,
        cx: &mut Context<Self>,
    ) {
        if self.current_run_token_for_session(&run.session_id) != run.token
            || self.is_session_running(&run.session_id)
            || !self.pane_shows_run(run)
        {
            return;
        }
        let mut page = None;
        self.transcript_for_pane(&run.pane_id).update(cx, |t, cx| {
            if detail.turns.len() >= t.turn_count() {
                t.set_turns(detail.turns, cx);
                page = Some(super::pagination::SessionPaginationState {
                    has_more: detail.has_more,
                    next_cursor: detail.next_cursor,
                    changes_partial: false,
                });
            } else {
                t.adopt_user_message_ids(&detail.turns, cx);
            }
        });
        if let Some(page) = page {
            self.set_pagination_for_session(&run.session_id, page, cx);
        }
        self.settled_turns_landed(run, cx);
        cx.notify();
    }

    /// Refresh what hangs off the turns' ids once the server has named them.
    fn settled_turns_landed(&mut self, run: &RunFollow, cx: &mut Context<Self>) {
        let history = user_prompt_history(&self.transcript_for_pane(&run.pane_id).read(cx).turns);
        self.composer_for_pane(&run.pane_id)
            .update(cx, |input, cx| input.set_prompt_history(history, cx));
        self.refresh_turn_changes_for_pane(&run.pane_id, &run.session_id, cx);
        let work_running = self
            .session_background_work
            .get(&run.session_id)
            .is_some_and(|list| list.iter().any(|work| work.status == "running"));
        if work_running {
            self.load_background_work(run.session_id.clone(), cx);
        }
    }

    /// Attach to an in-flight server run for this session (re-attach).
    pub fn attach_session_run_for_pane(
        &mut self,
        pane_id: String,
        session_id: String,
        wake_at: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        self.follow_session_run_for_pane(pane_id, session_id, wake_at, None, cx);
    }

    /// [`Self::attach_session_run_for_pane`], reading `first` when the run's
    /// stream is already open.
    pub(crate) fn follow_session_run_for_pane(
        &mut self,
        pane_id: String,
        session_id: String,
        wake_at: Option<i64>,
        first: Option<ChatEventStream>,
        cx: &mut Context<Self>,
    ) {
        if self.is_session_running(&session_id) {
            return;
        }

        // Resume the elapsed timer. A wake re-attach (`resumed` notification)
        // passes `wake_at` — the boundary's timestamp — because the run that
        // just started is the wake turn, not the original prompt; seeding from
        // `latest_user_prompt_at` would count the whole background-job idle
        // stretch. Other attaches keep the prompt's persisted send time so a
        // run re-attached after a restart does not restart from zero.
        let now = wake_at
            .or_else(|| {
                if self.active_session_for_pane(&pane_id).as_deref() == Some(session_id.as_str()) {
                    self.transcript_for_pane(&pane_id)
                        .read(cx)
                        .latest_user_prompt_at()
                } else {
                    None
                }
            })
            .unwrap_or_else(|| chrono::Utc::now().timestamp());
        self.set_session_running(&session_id, Some(now));
        let run_token = self.next_run_token_for_session(&session_id);

        // Record which pane this stream paints into, so a later open of the
        // chat in another pane (a desk switch re-homed it) can re-attach.
        self.session_run_panes
            .insert(session_id.clone(), pane_id.clone());

        if self.active_session_for_pane(&pane_id).as_deref() == Some(session_id.as_str()) {
            self.transcript_for_pane(&pane_id).update(cx, |t, cx| {
                t.resume_streaming(now, cx);
            });
        }

        let run = RunFollow {
            session_id,
            pane_id,
            token: run_token,
            started_at: now,
        };
        cx.spawn(async move |entity, cx| {
            follow_run(&entity, &run, first, true, cx).await;
            settle_followed_run(&entity, &run, cx).await;
        })
        .detach();
    }
}

fn owns_run(entity: &WeakEntity<ConsoleDesktopApp>, run: &RunFollow, cx: &AsyncApp) -> bool {
    cx.update(|cx| {
        entity
            .upgrade()
            .is_some_and(|app| app.read(cx).owns_run(run))
    })
}

/// The chat's client as it is now. Looked up again for every connection: a
/// server that moved to another of its addresses has a new one.
fn run_client(
    entity: &WeakEntity<ConsoleDesktopApp>,
    run: &RunFollow,
    cx: &AsyncApp,
) -> Option<ConsoleClient> {
    cx.update(|cx| {
        entity
            .upgrade()
            .map(|app| app.read(cx).client_for_session(&run.session_id))
    })
}

/// Stream a run into the app until it settles, reconnecting for as long as the
/// server says it is active. `first` is a stream already open; `just_loaded`
/// says the transcript was fetched a moment ago, so attaching without a cursor
/// leaves no gap.
async fn follow_run(
    entity: &WeakEntity<ConsoleDesktopApp>,
    run: &RunFollow,
    first: Option<ChatEventStream>,
    mut just_loaded: bool,
    cx: &AsyncApp,
) {
    const FIRST_DELAY: Duration = Duration::from_millis(250);
    const MAX_DELAY: Duration = Duration::from_secs(10);
    let transport = console_core::services::Transport;
    let mut next = first;
    let mut delay = FIRST_DELAY;
    let mut wakes = console_core::utils::wake::subscribe();
    // Frames were lost that the server cannot replay.
    let mut reload = false;
    loop {
        if !owns_run(entity, run, cx) {
            return;
        }
        let Some(client) = run_client(entity, run, cx) else {
            return;
        };
        let opened = match next.take() {
            Some(stream) => Ok(stream),
            None => {
                // Resume from this client's last seen frame when it streamed
                // this run before; without one, what was sent meanwhile is
                // only in the saved transcript.
                let since = cx.update(|cx| {
                    entity
                        .upgrade()
                        .and_then(|app| app.read(cx).run_last_seq.get(&run.session_id).copied())
                });
                reload |= since.is_none() && !just_loaded;
                transport.attach_run(&client, &run.session_id, since).await
            }
        };
        just_loaded = false;
        let mut stream = match opened {
            Ok(stream) => stream,
            Err(error) => {
                // No active run: it settled.
                if matches!(http_status(&error), Some(404 | 409)) {
                    return;
                }
                log::debug!("Run stream of {} reconnecting: {error:#}", run.session_id);
                console_core::utils::sync_log::note(format!(
                    "run {}: could not reconnect, retrying in {}ms: {error:#}",
                    run.session_id,
                    delay.as_millis()
                ));
                delay = if retry_delay(delay, &mut wakes, cx).await {
                    FIRST_DELAY
                } else {
                    (delay * 2).min(MAX_DELAY)
                };
                continue;
            }
        };
        // Fetched after the stream is open, so nothing falls in between.
        if reload {
            let page = SessionPageOptions {
                limit: Some(20),
                before: None,
            };
            match client.sessions.get(&run.session_id, Some(page)).await {
                Ok(detail) => {
                    reload = false;
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.reload_running_transcript(run, detail, cx)
                            });
                        }
                    });
                }
                Err(error) => {
                    log::debug!("Reloading {} failed: {error:#}", run.session_id);
                    console_core::utils::sync_log::note(format!(
                        "run {}: reload failed: {error:#}",
                        run.session_id
                    ));
                    delay = if retry_delay(delay, &mut wakes, cx).await {
                        FIRST_DELAY
                    } else {
                        (delay * 2).min(MAX_DELAY)
                    };
                    continue;
                }
            }
        }
        loop {
            match stream.next().await {
                Some(Ok(item)) => {
                    delay = FIRST_DELAY;
                    let step = cx.update(|cx| match entity.upgrade() {
                        Some(app) => app.update(cx, |this, cx| this.apply_run_item(run, item, cx)),
                        None => RunStep::Stop,
                    });
                    match step {
                        RunStep::Continue => {}
                        RunStep::Reset => {
                            console_core::utils::sync_log::note(format!(
                                "run {}: missed frames; reloading the chat",
                                run.session_id
                            ));
                            reload = true;
                            break;
                        }
                        RunStep::Stop => return,
                    }
                }
                Some(Err(error)) => {
                    log::debug!("Run stream of {} dropped: {error:#}", run.session_id);
                    console_core::utils::sync_log::note(format!(
                        "run {}: dropped: {error:#}",
                        run.session_id
                    ));
                    break;
                }
                None => break,
            }
        }
        delay = if retry_delay(delay, &mut wakes, cx).await {
            FIRST_DELAY
        } else {
            (delay * 2).min(MAX_DELAY)
        };
    }
}

/// [`finish_run`], with the chat marked so that the last messages announced on
/// the event stream do not start a reload of their own beside it.
async fn settle_followed_run(
    entity: &WeakEntity<ConsoleDesktopApp>,
    run: &RunFollow,
    cx: &AsyncApp,
) {
    let mark = |settling: bool| {
        cx.update(|cx| {
            if let Some(app) = entity.upgrade() {
                app.update(cx, |this, _| {
                    if settling {
                        this.settling_runs.insert(run.session_id.clone());
                    } else {
                        this.settling_runs.remove(&run.session_id);
                    }
                });
            }
        });
    };
    mark(true);
    finish_run(entity, run, cx).await;
    mark(false);
}

/// Bring the chat in line with what the server saved for a finished run: the
/// canonical last turn, its header and its file changes.
async fn finish_run(entity: &WeakEntity<ConsoleDesktopApp>, run: &RunFollow, cx: &AsyncApp) {
    let current = cx.update(|cx| {
        entity.upgrade().is_some_and(|app| {
            app.read(cx).current_run_token_for_session(&run.session_id) == run.token
        })
    });
    if !current {
        return;
    }
    let Some(client) = run_client(entity, run, cx) else {
        return;
    };
    let reload = match client.sessions.wait_until_settled(&run.session_id, 1).await {
        Ok(detail) => cx.update(|cx| match entity.upgrade() {
            Some(app) => app.update(cx, |this, cx| this.settle_run(run, detail, cx)),
            None => false,
        }),
        Err(error) => {
            log::warn!(
                "Could not refresh {} after its run: {error:#}",
                run.session_id
            );
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if this.current_run_token_for_session(&run.session_id) != run.token {
                            return;
                        }
                        this.set_session_running(&run.session_id, None);
                        if this.pane_shows_run(run) {
                            this.transcript_for_pane(&run.pane_id)
                                .update(cx, |t, cx| t.finish_streaming(cx));
                        }
                        cx.notify();
                    });
                }
            });
            false
        }
    };
    if !reload {
        return;
    }
    let page = SessionPageOptions {
        limit: Some(20),
        before: None,
    };
    if let Ok(detail) = client.sessions.get(&run.session_id, Some(page)).await {
        cx.update(|cx| {
            if let Some(app) = entity.upgrade() {
                app.update(cx, |this, cx| this.apply_settled_page(run, detail, cx));
            }
        });
    }
}
