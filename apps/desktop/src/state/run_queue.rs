//! Queued prompts: staging one behind the active turn, removing or editing it, and steering the run.

use console_core::{ImageAttachment, RunPromptDto, never_sent, reply_was_lost};
use gpui::Context;

use super::ConsoleDesktopApp;
use super::attachments::await_image_uploads;
use super::run::{SEND_ATTEMPTS, resend_allowed, send_retry_delay};

impl ConsoleDesktopApp {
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
}
