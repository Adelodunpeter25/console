//! Prompt submission and the streaming agent run: pushing the optimistic
//! user message, resolving/creating the session, consuming the SSE event
//! stream into the transcript, and settling canonical state afterwards.

use std::rc::Rc;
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
const SEND_ATTEMPTS: u32 = 5;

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

fn send_retry_delay(attempt: u32) -> Duration {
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
async fn resend_allowed(client: &ConsoleClient, error: &anyhow::Error, cx: &AsyncApp) -> bool {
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

    /// Stage `prompt` to run right after the active turn settles (POST /queue).
    /// Queued prompts stack: each runs after the one before it.
    pub fn queue_prompt_for_pane(
        &mut self,
        pane_id: String,
        prompt: String,
        attachments: Vec<ImageAttachment>,
        annotations: Vec<console_core::BrowserElementAnnotation>,
        context_files: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.stage_prompt_for_pane(
            pane_id,
            prompt,
            attachments,
            annotations,
            context_files,
            false,
            cx,
        );
    }

    /// A suggestion chip tapped mid-run: staged like any prompt, but whatever
    /// the user has typed in the composer stays put.
    pub fn queue_suggestion_for_pane(
        &mut self,
        pane_id: String,
        prompt: String,
        cx: &mut Context<Self>,
    ) {
        self.stage_prompt_for_pane(
            pane_id,
            prompt,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            true,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_prompt_for_pane(
        &mut self,
        pane_id: String,
        prompt: String,
        attachments: Vec<ImageAttachment>,
        annotations: Vec<console_core::BrowserElementAnnotation>,
        context_files: Vec<String>,
        keep_draft: bool,
        cx: &mut Context<Self>,
    ) {
        if prompt.trim().is_empty() {
            return;
        }
        let Some(session_id) = self.active_session_for_pane(&pane_id) else {
            self.submit_prompt_with_context(prompt, attachments, annotations, context_files, cx);
            return;
        };
        self.clear_error_for_session(&session_id, cx);
        let mut dq = RunPromptDto {
            prompt: prompt.clone(),
            context_files: if context_files.is_empty() {
                None
            } else {
                Some(context_files)
            },
            model_id: self
                .pane_selected_model(&pane_id)
                .as_ref()
                .map(|m| m.model_id.clone()),
            provider: self
                .pane_selected_model(&pane_id)
                .as_ref()
                .map(|m| m.provider.clone()),
            approval_mode: Some(self.pane_approval_mode(&pane_id).value().to_string()),
            thinking_level: self.pane_thinking_level(&pane_id),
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
        dq.client_message_id = Some(self.client_message_id_for(&session_id, &dq));
        let queued_item = console_core::QueuedPrompt {
            id: format!("queued-{}", chrono::Utc::now().timestamp_micros()),
            session_id: session_id.clone(),
            prompt: prompt.clone(),
            context_files: dq.context_files.clone().unwrap_or_default(),
            model_id: dq.model_id.clone(),
            provider: dq.provider.clone(),
            approval_mode: dq.approval_mode.clone(),
            thinking_level: console_core::queued_thinking_to_proto(dq.thinking_level),
            attachments: console_core::queued_attachments_to_proto(dq.attachments.clone()),
            annotations: console_core::queued_annotations_to_proto(dq.annotations.clone()),
            created_at: chrono::Utc::now().to_rfc3339(),
            source_provider: None,
        };
        let queued_id = queued_item.id.clone();
        self.add_queued_prompt_for_session(&session_id, queued_item);
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|s| s.id == session_id) {
                session.settled_at = None;
            }
        });

        if !keep_draft {
            self.composer_for_pane(&pane_id)
                .update(cx, |input, cx| input.clear(cx));
            self.set_attachments_for_pane(&pane_id, Vec::new());
            self.set_annotations_for_pane(&pane_id, Vec::new());
            self.clear_draft_for_session(Some(&session_id), cx);
            self.revoke_sidebar_draft(&session_id);
            self.composer_for_pane(&pane_id).update(cx, |input, cx| {
                // The server assigns the message id, so it is unknown here; the
                // history is rebuilt from the transcript once the run settles.
                input.record_prompt_history(
                    prompt.clone(),
                    dq.context_files.clone().unwrap_or_default(),
                    None,
                    cx,
                );
            });
        }
        let client = self.client_for_pane(&pane_id);
        let uploads = self.claim_image_uploads(&session_id, dq.attachments.as_deref());
        cx.spawn(async move |entity, cx| {
            if let Some(attachments) = dq.attachments.as_mut() {
                await_image_uploads(&entity, &session_id, uploads, attachments, cx).await;
            }
            let mut attempt = 0;
            let result = loop {
                match client.runs.queue_prompt(&session_id, dq.clone()).await {
                    Ok(queued) => break Ok(queued),
                    Err(error) => {
                        attempt += 1;
                        if attempt >= SEND_ATTEMPTS || !resend_allowed(&client, &error, cx).await {
                            break Err(error);
                        }
                        cx.background_executor()
                            .timer(send_retry_delay(attempt))
                            .await;
                    }
                }
            };
            cx.update(|cx| {
                let Some(app) = entity.upgrade() else { return };
                app.update(cx, |this, cx| {
                    match result {
                        Ok(queued) => {
                            let sid = queued.session_id.clone();
                            this.add_queued_prompt_for_session(&sid, queued);
                        }
                        Err(error) => {
                            let restored = !keep_draft
                                && this.restore_unsent_prompt(&pane_id, &session_id, dq, cx);
                            if restored {
                                this.remove_queued_prompt_for_session(&session_id, &queued_id);
                            }
                            this.set_unsent_error(&session_id, &error, restored, cx);
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
        cx.notify();
    }

    /// The id that names this prompt on every resend. A prompt put back into
    /// the composer after a failure and sent again unchanged keeps its first
    /// id, in case the server did take it.
    fn client_message_id_for(&mut self, session_id: &str, dto: &RunPromptDto) -> String {
        self.unsent_prompts
            .remove(session_id)
            .filter(|unsent| same_prompt(unsent, dto))
            .and_then(|unsent| unsent.client_message_id)
            .unwrap_or_else(new_client_message_id)
    }

    /// Put a prompt the server never confirmed back into the chat's composer,
    /// pictures and files included. False when the composer holds something
    /// newer, which is left alone.
    fn restore_unsent_prompt(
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
    fn set_unsent_error(
        &mut self,
        session_id: &str,
        error: &anyhow::Error,
        restored: bool,
        cx: &mut Context<Self>,
    ) {
        let message = if restored {
            format!("Message not sent. It is back in the message box. ({error})")
        } else {
            format!("Message not sent. ({error})")
        };
        self.set_persistent_error_for_session(session_id, message, cx);
    }

    pub fn delete_queued_prompt_for_pane(
        &mut self,
        pane_id: String,
        prompt_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.active_session_for_pane(&pane_id) else {
            return;
        };
        let removed = self.remove_queued_prompt_for_session(&session_id, &prompt_id);
        cx.notify();
        self.delete_server_queued_prompt(&session_id, &prompt_id, removed, cx);
    }

    pub fn edit_queued_prompt_for_pane(
        &mut self,
        pane_id: String,
        prompt_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.active_session_for_pane(&pane_id) else {
            return;
        };
        let Some(queued) = self.remove_queued_prompt_for_session(&session_id, &prompt_id) else {
            return;
        };
        let prompt = queued.prompt.clone();
        let attachments =
            console_core::queued_attachments_from_proto(&queued.attachments).unwrap_or_default();
        let annotations =
            console_core::queued_annotations_from_proto(&queued.annotations).unwrap_or_default();
        let context_files = queued.context_files;
        self.composer_for_pane(&pane_id).update(cx, |input, cx| {
            input.set_content_with_context_files(prompt.clone(), context_files, cx)
        });
        if !attachments.is_empty() {
            self.set_attachments_for_pane(&pane_id, attachments);
        }
        if !annotations.is_empty() {
            self.set_annotations_for_pane(&pane_id, annotations);
        }
        cx.notify();
        self.delete_server_queued_prompt(&session_id, &prompt_id, None, cx);
    }

    /// Drop one card from the server's queue so it does not run later too.
    /// `restore` goes back on screen if the server could not be told.
    fn delete_server_queued_prompt(
        &mut self,
        session_id: &str,
        prompt_id: &str,
        restore: Option<console_core::QueuedPrompt>,
        cx: &mut Context<Self>,
    ) {
        let client = self.client_for_session(session_id);
        let session_id = session_id.to_string();
        let prompt_id = prompt_id.to_string();
        cx.spawn(async move |entity, cx| {
            let Err(error) = client
                .runs
                .delete_queued_prompt(&session_id, &prompt_id)
                .await
            else {
                return;
            };
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Some(queued) = restore {
                            this.add_queued_prompt_for_session(&session_id, queued);
                        }
                        this.set_error_for_session(
                            &session_id,
                            format!("Queued message not removed, so it may still run. ({error})"),
                            cx,
                        );
                    });
                }
            });
        })
        .detach();
    }

    /// Send-now / steer a queued prompt by id (POST /steer/:queueId): the
    /// server pops it itself — pivoting the active turn, or starting it
    /// fresh when idle — so there is no delete-then-steer dance and no
    /// body to rebuild. The card pops optimistically; the server's
    /// queueUpdated follow and the full turnStart payload paint the rest.
    /// A 404 (another device drained or deleted it) just drops the card.
    pub fn steer_queued_prompt_for_pane(
        &mut self,
        pane_id: String,
        prompt_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.active_session_for_pane(&pane_id) else {
            return;
        };
        let Some(queued) = self.remove_queued_prompt_for_session(&session_id, &prompt_id) else {
            return;
        };
        let restore = queued.clone();
        cx.notify();
        let client = self.client_for_pane(&pane_id);
        let entity = cx.entity().downgrade();
        let queued_id = queued.id;
        cx.spawn(async move |_, cx| {
            if let Err(err) = client.runs.steer_queued(&session_id, &queued_id).await {
                let msg = format!("Unable to steer run: {err}");
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            // The prompt may already have drained elsewhere;
                            // restoring the stale card would double-run it,
                            // so only the error sticks.
                            this.set_error_for_session(&session_id, msg, cx);
                            if this.is_session_running(&session_id) {
                                this.add_queued_prompt_for_session(&session_id, restore);
                            }
                        });
                    }
                });
            }
        })
        .detach();
    }

    ///
    /// Cmd/Ctrl+Enter, and the queued card's "steer / send now". While a
    /// turn is running it steers — the staged queued prompt if one exists,
    /// otherwise the freshly typed composer text. When the session is
    /// idle there is nothing to pivot, so it sends instead — either the
    /// staged prompt or the composer text as a fresh run.
    pub fn submit_steer_for_pane(
        &mut self,
        pane_id: String,
        prompt: String,
        context_files: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let running = self.is_active_session_running_for_pane(&pane_id);
        if let Some(queued) = self.queued_prompt_for_pane(&pane_id) {
            // Steer with the staged prompt; any freshly typed text stays in
            // the composer so it is not lost. The server decides pivot vs
            // fresh start by id, idle or not.
            self.steer_queued_prompt_for_pane(pane_id, queued.id, cx);
            return;
        }
        if prompt.trim().is_empty() {
            return;
        }
        if !running {
            self.active_pane_id = Some(pane_id.clone());
            self.selected_session_id = self.active_session_for_pane(&pane_id);
            let attachments = self.attachments_for_pane(&pane_id).to_vec();
            let annotations = self.annotations_for_pane(&pane_id).to_vec();
            self.submit_prompt_with_context(prompt, attachments, annotations, context_files, cx);
            return;
        }
        let attachments = self.attachments_for_pane(&pane_id).to_vec();
        let annotations = self.annotations_for_pane(&pane_id).to_vec();
        let Some(session_id) = self.active_session_for_pane(&pane_id) else {
            return;
        };
        self.set_attachments_for_pane(&pane_id, Vec::new());
        self.set_annotations_for_pane(&pane_id, Vec::new());
        self.steer_composer_prompt(
            pane_id,
            session_id,
            prompt,
            attachments,
            annotations,
            context_files,
            cx,
        );
    }
    /// Steer freshly typed composer text into the running turn. If the run
    /// settles before the steer lands, queue the prompt instead so it is
    /// not silently lost.
    fn steer_composer_prompt(
        &mut self,
        pane_id: String,
        session_id: String,
        prompt: String,
        attachments: Vec<ImageAttachment>,
        annotations: Vec<console_core::BrowserElementAnnotation>,
        context_files: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.clear_error_for_session(&session_id, cx);
        let mut dto = RunPromptDto {
            prompt: prompt.clone(),
            context_files: if context_files.is_empty() {
                None
            } else {
                Some(context_files.clone())
            },
            model_id: self
                .pane_selected_model(&pane_id)
                .as_ref()
                .map(|m| m.model_id.clone()),
            provider: self
                .pane_selected_model(&pane_id)
                .as_ref()
                .map(|m| m.provider.clone()),
            approval_mode: Some(self.pane_approval_mode(&pane_id).value().to_string()),
            thinking_level: self.pane_thinking_level(&pane_id),
            attachments: if attachments.is_empty() {
                None
            } else {
                Some(attachments)
            },
            annotations: if annotations.is_empty() {
                None
            } else {
                Some(annotations.clone())
            },
            client_message_id: None,
        };
        dto.client_message_id = Some(self.client_message_id_for(&session_id, &dto));
        let client = self.client_for_session(&session_id);
        let uploads = self.claim_image_uploads(&session_id, dto.attachments.as_deref());
        cx.spawn(async move |entity, cx| {
            if let Some(attachments) = dto.attachments.as_mut() {
                await_image_uploads(&entity, &session_id, uploads, attachments, cx).await;
            }
            let mut attempt = 0;
            let error = loop {
                let Err(error) = client.runs.steer(&session_id, dto.clone()).await else {
                    return;
                };
                attempt += 1;
                if attempt >= SEND_ATTEMPTS || !resend_allowed(&client, &error, cx).await {
                    break error;
                }
                cx.background_executor()
                    .timer(send_retry_delay(attempt))
                    .await;
            };
            cx.update(|cx| {
                let Some(app) = entity.upgrade() else { return };
                app.update(cx, |this, cx| {
                    // Only a server that answered can have refused because the
                    // run was over; then the prompt is queued instead.
                    let attachments = dto.attachments.clone().unwrap_or_default();
                    let shown = this.active_session_for_pane(&pane_id).as_deref()
                        == Some(session_id.as_str());
                    if !shown || never_sent(&error) || reply_was_lost(&error) {
                        let restored = this.restore_unsent_prompt(&pane_id, &session_id, dto, cx);
                        // With something newer in the composer the prompt goes on
                        // as a queue card, under the same id. The pane may show
                        // another chat by now, which must not get it.
                        if restored || !shown {
                            this.set_unsent_error(&session_id, &error, restored, cx);
                            return;
                        }
                    }
                    this.stage_prompt_for_pane(
                        pane_id,
                        prompt,
                        attachments,
                        annotations,
                        context_files,
                        true,
                        cx,
                    );
                    let message = format!("Unable to steer run: {error}");
                    this.set_error_for_session(&session_id, message, cx);
                });
            });
        })
        .detach();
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

    /// Process a single incoming agent run event for a given session and pane.
    fn process_agent_event(
        &mut self,
        run_session_id: &str,
        run_pane_id: &str,
        event: AgentSessionEvent,
        cx: &mut Context<Self>,
    ) {
        let pane_shows_run =
            self.active_session_for_pane(run_pane_id).as_deref() == Some(run_session_id);

        match event {
            AgentSessionEvent::ModelStreamPart { part } => {
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        match &part.part {
                            Some(console_core::ModelStreamPartKind::Text(text)) => {
                                t.append_assistant_text(text, cx);
                            }
                            Some(console_core::ModelStreamPartKind::Thinking(thinking)) => {
                                t.append_assistant_thinking(thinking, cx);
                            }
                            Some(console_core::ModelStreamPartKind::ToolCall(preview)) => {
                                // The wire preview carries id+name plus the
                                // server-classified fields; args arrive with
                                // the toolExecutionStart frame.
                                t.upsert_assistant_tool_call(
                                    console_core::ToolCall {
                                        id: preview.id.clone(),
                                        name: preview.name.clone(),
                                        arguments: serde_json::Value::Null,
                                        thought_signature: None,
                                        label: preview.label.clone(),
                                        kind_flags: preview.kind_flags,
                                        icon: preview.icon.clone(),
                                        summary: None,
                                        arguments_message_id: None,
                                    },
                                    cx,
                                );
                            }
                            None => {}
                        }
                    });
                }
            }
            AgentSessionEvent::ModelStreamEnd { turn, .. } => {
                if let Some(turn) = turn
                    .as_ref()
                    .map(console_core::AssistantMessage::from_proto_assistant)
                    && pane_shows_run
                {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.finalize_assistant_message(turn, cx);
                    });
                }
            }
            AgentSessionEvent::AskQuestion { request } => {
                self.set_pending_question_for_session(
                    run_session_id,
                    Some(console_core::AskQuestionRequest::from_proto(&request)),
                );
                self.clear_question_selected_for_session(run_session_id);
                self.clear_question_inputs_for_session(run_session_id, cx);
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.pause_run_for_question(cx);
                    });
                }
            }
            AgentSessionEvent::QuestionResolved { request_id } => {
                if self
                    .pending_questions
                    .get(run_session_id)
                    .is_some_and(|q| q.request_id == request_id)
                {
                    self.set_pending_question_for_session(run_session_id, None);
                    self.clear_question_selected_for_session(run_session_id);
                    self.clear_question_inputs_for_session(run_session_id, cx);
                }
            }
            AgentSessionEvent::ToolExecutionStart { calls } => {
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.upsert_assistant_tool_calls(
                            calls
                                .iter()
                                .map(console_core::ToolCall::from_proto)
                                .collect(),
                            cx,
                        );
                    });
                }
            }
            AgentSessionEvent::ToolExecutionResult {
                result,
                result_message_id,
                result_size,
            } => {
                if pane_shows_run {
                    let mut result = console_core::ToolResult::from_proto(&result);
                    let size = result_size.unwrap_or(0);
                    // Only a preview came along; expanding the row fetches the
                    // rest, like a result a history page left out.
                    if size > console_core::LIVE_RESULT_PREVIEW_BYTES
                        && let Some(message_id) = result_message_id.filter(|id| !id.is_empty())
                    {
                        result.omitted_size = u32::try_from(size).unwrap_or(u32::MAX);
                        result.result_message_id = Some(message_id);
                    }
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.append_tool_results(vec![result], cx);
                    });
                }
            }
            AgentSessionEvent::ToolExecutionEnd { results } => {
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.append_tool_results(
                            results
                                .iter()
                                .map(console_core::ToolResult::from_proto)
                                .collect(),
                            cx,
                        );
                    });
                }
                self.refresh_file_tree_after_step(cx);
            }
            AgentSessionEvent::SubagentStart { event } => {
                let console_core::SubagentStartEvent {
                    subagent_id,
                    parent_tool_call_id,
                    name,
                    role,
                    prompt,
                    model: _,
                } = event;
                // Wire optionals are absent when the server omits them; the
                // session rows below use plain strings.
                let parent_tool_call_id = parent_tool_call_id.unwrap_or_default();
                let list = self
                    .session_subagents
                    .entry(run_session_id.to_string())
                    .or_insert_with(|| Rc::from([]));
                super::types::rc_slice_edit(list, |list_mut| {
                    if let Some(existing) =
                        list_mut.iter_mut().find(|s| s.subagent_id == subagent_id)
                    {
                        existing.name = name;
                        existing.role = role;
                        existing.prompt = prompt;
                        existing.status = "running".to_string();
                    } else {
                        list_mut.push(console_core::types::SubagentInfo {
                            subagent_id,
                            parent_tool_call_id,
                            name,
                            role,
                            prompt,
                            current_turn: 1,
                            status: "running".to_string(),
                            summary: None,
                            error: None,
                            activities: Vec::new(),
                            ..Default::default()
                        });
                    }
                });
            }
            AgentSessionEvent::SubagentActivity { event } => {
                let console_core::SubagentActivityEvent {
                    subagent_id,
                    turn_index,
                    tool_call_id,
                    tool_name,
                    args,
                    status,
                    error,
                } = event;
                let tool_call_id = tool_call_id.unwrap_or_default();
                let tool_name = tool_name.unwrap_or_default();
                if let Some(list) = self.session_subagents.get_mut(run_session_id) {
                    super::types::rc_slice_update(list, |list_mut| {
                        if let Some(subagent) =
                            list_mut.iter_mut().find(|s| s.subagent_id == subagent_id)
                        {
                            subagent.current_turn = subagent.current_turn.max(turn_index);
                            if let Some(act) = subagent
                                .activities
                                .iter_mut()
                                .find(|a| a.tool_call_id == tool_call_id)
                            {
                                act.status = status;
                                if error.is_some() {
                                    act.error = error;
                                }
                            } else {
                                subagent.activities.push(
                                    console_core::types::SubagentActivityItem {
                                        turn_index,
                                        tool_call_id,
                                        tool_name,
                                        summary: None,
                                        args,
                                        status,
                                        error,
                                    },
                                );
                            }
                        }
                    });
                }
            }
            AgentSessionEvent::SubagentEnd { event } => {
                let console_core::SubagentEndEvent {
                    subagent_id,
                    status,
                    summary,
                    error,
                    total_turns,
                } = event;
                if let Some(list) = self.session_subagents.get_mut(run_session_id) {
                    if status == "completed" {
                        super::types::rc_slice_edit(list, |list_mut| {
                            list_mut.retain(|s| s.subagent_id != subagent_id);
                        });
                    } else {
                        super::types::rc_slice_update(list, |list_mut| {
                            if let Some(subagent) =
                                list_mut.iter_mut().find(|s| s.subagent_id == subagent_id)
                            {
                                subagent.status = status;
                                if summary.is_some() {
                                    subagent.summary = summary;
                                }
                                if error.is_some() {
                                    subagent.error = error;
                                }
                                if total_turns > 0 {
                                    subagent.current_turn = total_turns;
                                }
                            }
                        });
                    }
                }
            }
            AgentSessionEvent::BackgroundWorkStarted { work }
            | AgentSessionEvent::BackgroundWorkProgress { work }
            | AgentSessionEvent::BackgroundWorkCompleted { work }
            | AgentSessionEvent::BackgroundWorkFailed { work }
            | AgentSessionEvent::BackgroundWorkCancelled { work } => {
                // Feeds the shell banner and the Shells inspector tab; the
                // transcript itself is untouched.
                self.upsert_background_work(run_session_id, work, cx);
            }
            AgentSessionEvent::BackgroundWorkContinue { message, work } => {
                for item in work {
                    self.upsert_background_work(run_session_id, item, cx);
                }
                // Record the wake for post-reload boundary reconstruction and
                // the resumed-attach timer seed, then split the transcript's
                // run grouping so wake-turn tool calls don't merge into the
                // previous prompt's block.
                let records = self
                    .wake_records
                    .entry(run_session_id.to_string())
                    .or_default();
                records.push(console_core::WakeRecord {
                    message: message.clone(),
                    at: chrono::Utc::now().timestamp(),
                });
                if records.len() > 16 {
                    let excess = records.len() - 16;
                    records.drain(..excess);
                }
                if pane_shows_run {
                    let at = chrono::Utc::now().timestamp();
                    self.wake_boundary_pushed_at
                        .insert(run_session_id.to_string(), at);
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.push_run_boundary(message.clone(), at, cx);
                    });
                }
            }
            AgentSessionEvent::Compaction { summary, .. } => {
                let label = if summary.trim().is_empty() {
                    "Context compacted".to_string()
                } else {
                    summary
                };
                if pane_shows_run {
                    let at = chrono::Utc::now().timestamp();
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.push_run_boundary(label, at, cx);
                    });
                }
            }
            AgentSessionEvent::TurnStart {
                prompt,
                source: event_source,
                source_provider: event_source_provider,
                user_message,
            } => {
                self.set_agent_notice_for_session(run_session_id, None);
                // Paint the bubble when the server says this turn is not a
                // local optimistic send — a source-tagged wake, or a drained
                // queued prompt / steer whose full message rode along. A
                // plain local send already painted its bubble and only the
                // trailing check remains to skip the duplicate.
                let is_server_turn = event_source.is_some() || user_message.is_some();
                if is_server_turn && pane_shows_run {
                    let already_present = self
                        .transcript_for_pane(run_pane_id)
                        .read(cx)
                        .has_trailing_user_message(&prompt, event_source.as_deref());
                    if !already_present {
                        let now = chrono::Utc::now().timestamp();
                        let user_msg = match &user_message {
                            Some(u) => console_core::AgentMessage::user_from_proto(u, Some(now)),
                            None => console_core::AgentMessage::User {
                                id: None,
                                content: prompt,
                                attachments: None,
                                context_files: None,
                                annotations: None,
                                created_at: Some(now),
                                approval_mode: None,
                                source: event_source,
                                source_provider: event_source_provider,
                                display_text: None,
                                mentions: Vec::new(),
                            },
                        };
                        self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                            t.push_message(user_msg, cx);
                            t.begin_streaming(cx);
                        });
                    }
                }
            }
            AgentSessionEvent::ContextUpdate { context } => {
                self.context_usage
                    .insert(run_session_id.to_owned(), context);
                cx.notify();
            }
            AgentSessionEvent::TurnEnd { .. } => {
                self.set_pending_question_for_session(run_session_id, None);
                self.clear_question_selected_for_session(run_session_id);
                self.refresh_file_tree_after_step(cx);
            }
            AgentSessionEvent::SessionEnd => {
                // A mid-chain sessionEnd (server auto-popped a queued prompt
                // and the next turn follows on this same stream) must not
                // tear down running state: the SSE loop breaks as soon as
                // `is_session_running` is false and would miss the queued
                // turn's events, leaving the UI stale until the tab reloads.
                let chained = !self.queued_prompts_for_session(run_session_id).is_empty();
                self.set_pending_question_for_session(run_session_id, None);
                self.clear_question_selected_for_session(run_session_id);
                self.clear_question_inputs_for_session(run_session_id, cx);
                if !chained {
                    self.set_session_running(run_session_id, None);
                    if pane_shows_run {
                        self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                            t.finish_streaming(cx);
                        });
                    }
                    // The user is watching this chat finish: that is seeing
                    // the result, so it must not light up unread. The server
                    // marked it unread when the run ended, so report the read
                    // now; the dot never needs to appear on a chat on screen.
                    if pane_shows_run && self.is_window_active {
                        self.schedule_read_after_finish(run_session_id, cx);
                    }
                }
                self.refresh_file_tree_after_step(cx);
            }
            AgentSessionEvent::SessionStart {
                started_at: server_started_at,
                elapsed_ms,
            } => {
                self.set_agent_notice_for_session(run_session_id, None);
                self.clear_suggestions(run_session_id, cx);
                // A chained queued turn re-announces sessionStart on the same
                // stream. Re-engage streaming so the auto-sent prompt visibly
                // keeps working even if queueUpdated(null) arrived out of
                // order or with an empty local queue.
                let started_at = if let Some(elapsed_ms) = elapsed_ms.filter(|ms| *ms >= 0) {
                    chrono::Utc::now().timestamp() - elapsed_ms / 1000
                } else if let Some(value) = server_started_at
                    .as_deref()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                {
                    value.timestamp()
                } else {
                    self.running_sessions
                        .get(run_session_id)
                        .copied()
                        .unwrap_or_else(|| chrono::Utc::now().timestamp())
                };
                self.set_session_running(run_session_id, Some(started_at));
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.resume_streaming(started_at, cx);
                    });
                }
            }
            AgentSessionEvent::SessionTitleUpdated { title } => {
                self.update_sessions(|sessions| {
                    if let Some(session) = sessions
                        .iter_mut()
                        .find(|session| session.id == run_session_id)
                    {
                        session.title = title.clone();
                    }
                });
                self.update_session_title_in_panes(run_session_id, &title, cx);
            }
            AgentSessionEvent::SessionApprovalModeUpdated { approval_mode } => {
                let mode = console_core::ApprovalMode::from_value(&approval_mode);
                self.set_pane_approval_mode(run_pane_id, mode);
                let pane_ids: Vec<String> = self.workspace_pane_states.keys().cloned().collect();
                for pane_id in pane_ids {
                    if self.active_session_for_pane(&pane_id).as_deref() == Some(run_session_id) {
                        self.set_pane_approval_mode(&pane_id, mode);
                    }
                }
                cx.notify();
            }
            AgentSessionEvent::QueueUpdated {
                queued_prompts,
                drained,
                ..
            } => {
                let remote = queued_prompts.unwrap_or_default();
                if !drained {
                    // Queued, edited, deleted here or elsewhere, or cleared by
                    // a stop: the server's list is the queue, and no turn began.
                    self.set_queue_from_server(run_session_id, remote);
                } else {
                    // A staged prompt just started running. The full turnStart
                    // payload paints its bubble with attachments, so here we
                    // only drop the card and restart the turn timer — the
                    // drained prompt is a new turn, not a continuation.
                    self.set_queue_from_server(run_session_id, remote);
                    let started_at = chrono::Utc::now().timestamp();
                    self.set_session_running(run_session_id, Some(started_at));
                    if pane_shows_run {
                        self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                            t.resume_streaming(started_at, cx);
                        });
                    }
                }
            }

            AgentSessionEvent::Error { error } => {
                self.set_session_running(run_session_id, None);
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.finish_streaming(cx);
                    });
                }
                let message = error.message.trim();
                if !message.is_empty() {
                    self.set_error_for_session(
                        &run_session_id,
                        format!("Agent run failed: {message}"),
                        cx,
                    );
                }
            }
            _ => {}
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
            follow_run(&entity, &run, None, true, cx).await;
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
                            reload = true;
                            break;
                        }
                        RunStep::Stop => return,
                    }
                }
                Some(Err(error)) => {
                    log::debug!("Run stream of {} dropped: {error:#}", run.session_id);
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
