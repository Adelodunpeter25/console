//! Speech-to-text credential state for the Providers settings page, and the
//! composer dictation flow that records and transcribes.
//!
//! Separate from state/provider_credentials.rs, which is the pasted key for
//! LLM providers. Speech-to-text stores Cloudflare, Groq or OpenAI credentials on the
//! server for transcription — not chat credentials — so it gets its own
//! section and state, modeled on GitHub's section (state/github.rs).
//!
//! No key is retained in app state. It goes from the sheet input into the
//! request body and is dropped when the request completes; what is cached is
//! only the token-free status.

use super::ConsoleDesktopApp;
use super::types::InMemoryDraft;
use gpui::Context;
use std::time::Duration;

/// Speech-to-text credential state for the Providers page. Its own entity, so a
/// credential save repaints the settings page instead of the whole app.
pub struct SttSettings {
    pub status: Option<console_core::types::SttStatus>,
    /// Provider selected in the connect sheet: "cloudflare", "groq" or "openai".
    pub provider: String,
    /// True while a credential is being saved, switched or removed, so the row
    /// can disable its buttons rather than firing duplicate requests.
    pub busy: bool,
    /// Whether the credentials form is showing.
    pub form_open: bool,
    /// Server-authored failure text, shown verbatim. Cleared on any new action.
    pub error: Option<String>,
}

impl Default for SttSettings {
    fn default() -> Self {
        Self {
            status: None,
            provider: "cloudflare".to_string(),
            busy: false,
            form_open: false,
            error: None,
        }
    }
}

impl ConsoleDesktopApp {
    /// Ask the server for the stored speech-to-text account state.
    ///
    /// Reported, not silent, for GitHub's reason: "Not connected" must mean
    /// "no credential", and a failed fetch rendering the same text made an
    /// unreachable backend indistinguishable from a disconnected account.
    pub fn refresh_stt_status(&mut self, cx: &mut Context<Self>) {
        let client = self.client_for_selected_server();
        let server = self.settings_server_id();
        cx.spawn(async move |entity, cx| {
            let result = client.stt.status().await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if !this.settings_still_shows(&server) {
                            return;
                        }
                        this.stt.update(cx, |stt, cx| {
                            match result {
                                Ok(status) => {
                                    stt.status = Some(status);
                                    stt.error = None;
                                }
                                Err(error) => stt.error = Some(error.to_string()),
                            }
                            cx.notify();
                        });
                        // The composer's mic button follows the status.
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Store one provider's credential on the server and make it active.
    /// Both fields are required for Cloudflare; Groq and OpenAI need only a key.
    /// The key is written into the request body and never retained.
    pub fn save_stt_config(
        &mut self,
        provider: String,
        account_id: String,
        api_key: String,
        cx: &mut Context<Self>,
    ) {
        let provider = provider.trim().to_lowercase();
        let mut account_id = account_id.trim().to_string();
        let api_key = api_key.trim().to_string();
        let started = self.stt.update(cx, |stt, cx| {
            if provider != "cloudflare" && provider != "groq" && provider != "openai" && provider != "tinyasr" {
                stt.error = Some("Unknown speech-to-text provider.".to_string());
                cx.notify();
                return false;
            }
            if provider != "tinyasr" && api_key.is_empty() {
                stt.error = Some("An API key is required.".to_string());
                cx.notify();
                return false;
            }
            if provider == "cloudflare" && account_id.is_empty() {
                stt.error =
                    Some("A Cloudflare account ID and API token are both required.".to_string());
                cx.notify();
                return false;
            }
            if provider == "groq" || provider == "openai" || provider == "tinyasr" {
                account_id.clear();
            }
            if stt.busy {
                return false;
            }
            stt.busy = true;
            stt.error = None;
            cx.notify();
            true
        });
        if !started {
            return;
        }

        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client
                .stt
                .set_config(&provider, &account_id, &api_key)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.finish_stt_change(result.map(|r| r.status), cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Switch the active provider without resending its key.
    pub fn activate_stt_provider(&mut self, provider: String, cx: &mut Context<Self>) {
        if !self.begin_stt_change(cx) {
            return;
        }

        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client.stt.set_active(&provider).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.finish_stt_change(result.map(|r| r.status), cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Remove the stored credentials. Safe to call when already disconnected.
    pub fn disconnect_stt(&mut self, cx: &mut Context<Self>) {
        if !self.begin_stt_change(cx) {
            return;
        }

        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client.stt.clear_config().await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.stt.update(cx, |stt, cx| {
                            stt.busy = false;
                            // Drop the cached status either way: if the remove
                            // call failed but the credential is gone, a stale
                            // "Connected" row would be worse than showing
                            // disconnected.
                            stt.status = None;
                            if let Err(error) = result {
                                stt.error = Some(error.to_string());
                            }
                            cx.notify();
                        });
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Mark a credential call in flight. False when one already is.
    fn begin_stt_change(&mut self, cx: &mut Context<Self>) -> bool {
        self.stt.update(cx, |stt, cx| {
            if stt.busy {
                return false;
            }
            stt.busy = true;
            stt.error = None;
            cx.notify();
            true
        })
    }

    fn finish_stt_change<E: std::fmt::Display>(
        &mut self,
        result: Result<Option<console_core::types::SttStatus>, E>,
        cx: &mut Context<Self>,
    ) {
        self.stt.update(cx, |stt, cx| {
            match result {
                Ok(status) => {
                    if let Some(status) = status {
                        stt.status = Some(status);
                    }
                    stt.error = None;
                }
                // The server's wording is already written to be shown as-is, so
                // pass it through rather than rewriting it.
                Err(error) => stt.error = Some(error.to_string()),
            }
            stt.busy = false;
            cx.notify();
        });
        cx.notify();
    }

    /// Show or hide the credentials form.
    pub fn set_stt_form_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.stt.update(cx, |stt, cx| {
            stt.form_open = open;
            // Closing the form must not leave the previous failure on screen.
            if !open {
                stt.error = None;
            }
            cx.notify();
        });
    }

    /// Open the sheet with a particular provider preselected.
    pub fn open_stt_config(&mut self, provider: String, cx: &mut Context<Self>) {
        self.stt.update(cx, |stt, cx| {
            stt.provider = provider;
            stt.error = None;
            stt.form_open = true;
            cx.notify();
        });
    }

    /// The sheet's provider tabs share the two credential inputs, so the
    /// selected provider is the only piece of form state kept here.
    pub fn set_stt_provider(&mut self, provider: String, cx: &mut Context<Self>) {
        self.stt.update(cx, |stt, cx| {
            stt.provider = provider;
            cx.notify();
        });
    }

    /// The composer's mic button is enabled only when the server can actually
    /// transcribe — an unconfigured button that fails on tap is worse than a
    /// visibly disabled one.
    pub fn stt_enabled(&self, cx: &gpui::App) -> bool {
        self.stt.read(cx).status.as_ref().and_then(|s| s.configured) == Some(true)
    }

    /// Mic button click: start a take when idle, stop + transcribe when
    /// recording. While a transcription is in flight the button is inert.
    /// Show a dictation failure and schedule its auto-dismiss, mirroring the
    /// banner logic in state/errors.rs: every mic error vanishes after a few
    /// seconds unless a newer one replaces it first.
    fn set_mic_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.stt_mic_error_generation = self.stt_mic_error_generation.wrapping_add(1);
        let generation = self.stt_mic_error_generation;
        self.stt_mic_error = Some(message);
        cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if this.stt_mic_error_generation == generation {
                            this.stt_mic_error = None;
                            cx.notify();
                        }
                    });
                }
            });
        })
        .detach();
    }

    /// Dismiss the mic error now (its ✕, or any new dictation action).
    pub fn clear_mic_error(&mut self, cx: &mut Context<Self>) {
        if self.stt_mic_error.take().is_some() {
            self.stt_mic_error_generation = self.stt_mic_error_generation.wrapping_add(1);
            cx.notify();
        }
    }

    pub fn toggle_stt_recording(&mut self, pane_id: String, cx: &mut Context<Self>) {
        if self.stt_transcribing {
            return;
        }
        if self.stt_recorder.is_some() {
            self.stop_speech_recording(cx);
            return;
        }
        if !self.stt_enabled(cx) {
            return;
        }
        self.start_speech_recording(pane_id, cx);
    }

    fn start_speech_recording(&mut self, pane_id: String, cx: &mut Context<Self>) {
        self.clear_mic_error(cx);
        let recorder = match crate::recording::Recorder::start() {
            Ok(recorder) => recorder,
            Err(error) => {
                self.set_mic_error(
                    format!(
                        "Couldn't access the microphone. {error} In System Settings, allow microphone access for Console."
                    ),
                    cx,
                );
                return;
            }
        };
        self.stt_recorder = Some(recorder);
        self.stt_recording_session = self.active_session_for_pane(&pane_id);
        self.stt_recording_pane = Some(pane_id);
        self.stt_recording_started_at = Some(std::time::Instant::now());
        self.stt_recording_secs = 0;
        self.stt_waveform = std::rc::Rc::from([]);
        self.stt_waveform_level = 0.02;
        cx.notify();
        self.tick_speech_recording(cx);
    }

    /// Keep the elapsed label and the live waveform repainting while a take
    /// is running. The loop exits on its own when the recorder is gone — no
    /// thread handle to join. Sampling at ~18 Hz from the captured samples:
    /// cheap, and about as often as bars can usefully move.
    fn tick_speech_recording(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |entity, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(55))
                    .await;
                let keep_going = cx
                    .update(|cx| {
                        entity.upgrade().map(|this| {
                            this.update(cx, |this, cx| {
                                if this.stt_recorder.is_none() {
                                    return false;
                                }
                                let elapsed = this
                                    .stt_recording_started_at
                                    .map(|at| at.elapsed().as_secs() as u32)
                                    .unwrap_or(0);
                                // Stop at the cap; a compressed 120s take is ~0.5 MB.
                                if u64::from(elapsed) >= crate::recording::MAX_RECORD_SECONDS {
                                    this.stt_recording_secs = elapsed;
                                    this.stop_speech_recording(cx);
                                    return false;
                                }
                                // Smooth the raw peak: fast attack so speech
                                // lands at once, slower release so bars ramp
                                // down through a pause instead of dropping.
                                let peak = this
                                    .stt_recorder
                                    .as_ref()
                                    .map(|r| r.take_level())
                                    .unwrap_or(0.0);
                                let target = (peak * 1.8).clamp(0.02, 1.0);
                                let level = if target > this.stt_waveform_level {
                                    this.stt_waveform_level
                                        + (target - this.stt_waveform_level) * 0.7
                                } else {
                                    this.stt_waveform_level
                                        + (target - this.stt_waveform_level) * 0.35
                                };
                                this.stt_waveform_level = level;
                                let mut levels = this.stt_waveform.to_vec();
                                levels.push(level);
                                if levels.len() > 240 {
                                    levels.drain(..levels.len() - 240);
                                }
                                this.stt_waveform = std::rc::Rc::from(levels.as_slice());
                                if elapsed != this.stt_recording_secs {
                                    this.stt_recording_secs = elapsed;
                                }
                                cx.notify();
                                true
                            })
                        })
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// Discard the live take without transcribing. Dropping the recorder
    /// releases the stream and its samples.
    pub fn cancel_speech_recording(&mut self, cx: &mut Context<Self>) {
        if self.stt_recorder.take().is_none() {
            return;
        }
        self.stt_recording_pane = None;
        self.stt_recording_session = None;
        self.stt_recording_started_at = None;
        self.stt_recording_secs = 0;
        self.stt_waveform = std::rc::Rc::from([]);
        self.stt_waveform_level = 0.02;
        self.clear_mic_error(cx);
        cx.notify();
    }

    /// Stop the take and transcribe it. The audio never touches disk: it is
    /// encoded to Opus in memory, sent once, and dropped.
    fn stop_speech_recording(&mut self, cx: &mut Context<Self>) {
        let Some(recorder) = self.stt_recorder.take() else {
            return;
        };
        let pane_id = self.stt_recording_pane.take();
        let session_id = self.stt_recording_session.take();
        self.stt_recording_started_at = None;
        self.stt_recording_secs = 0;

        let audio = match recorder.stop_into_opus() {
            Ok(audio) if !audio.is_empty() => audio,
            Ok(_) => {
                self.set_mic_error(
                    "Nothing was recorded — check the microphone and try again.".to_string(),
                    cx,
                );
                return;
            }
            Err(error) => {
                self.set_mic_error(error.to_string(), cx);
                return;
            }
        };

        self.stt_transcribing = true;
        cx.notify();
        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client.stt.transcribe(&audio).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.stt_transcribing = false;
                        this.stt_waveform = std::rc::Rc::from([]);
                        this.stt_waveform_level = 0.02;
                        match (result, pane_id.as_deref()) {
                            (Ok(transcript), Some(pane)) if !transcript.text.trim().is_empty() => {
                                let text = transcript.text.trim();
                                match session_id.as_deref() {
                                    Some(session) => this.deliver_transcript(session, text, cx),
                                    None => this.insert_transcript(pane, text, cx),
                                }
                                this.clear_mic_error(cx);
                            }
                            (Ok(_), _) => {
                                this.set_mic_error(
                                    "I couldn't hear anything — try again.".to_string(),
                                    cx,
                                );
                            }
                            (Err(error), _) => {
                                this.set_mic_error(format!("Transcription failed: {error}"), cx);
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Add the transcript to the chat it was recorded in: its composer when it
    /// is on screen, otherwise the draft that composer opens with.
    fn deliver_transcript(&mut self, session_id: &str, text: &str, cx: &mut Context<Self>) {
        if let Some(pane_id) = self.pane_showing_session(session_id) {
            self.insert_transcript(&pane_id, text, cx);
            return;
        }
        let draft = self
            .drafts
            .entry(session_id.to_string())
            .or_insert_with(|| InMemoryDraft {
                prompt: String::new(),
                updated_at: 0,
                mentions: Vec::new(),
                context_files: Vec::new(),
                attachments: Vec::new(),
                annotations: Vec::new(),
                floating: None,
            });
        if !draft.prompt.trim().is_empty() {
            draft.prompt.push(' ');
        }
        draft.prompt.push_str(text);
        draft.updated_at = chrono::Utc::now().timestamp_millis();
        self.sidebar_draft_ids.insert(session_id.to_string());
        self.schedule_draft_push(session_id.to_string(), cx);
    }

    /// Append the transcript to the pane's draft. Existing text is kept, so
    /// dictating mid-draft composes rather than clobbers. The floating
    /// composer's reserved key routes to the card's input instead of a pane.
    fn insert_transcript(&mut self, pane_id: &str, text: &str, cx: &mut Context<Self>) {
        let composer = if pane_id == super::floating_composer::FLOATING_KEY {
            self.floating_composer.input.clone()
        } else {
            self.composer_for_pane(pane_id)
        };
        let existing = composer.read(cx).content().to_string();
        let body = if existing.trim().is_empty() {
            text.to_string()
        } else {
            format!("{} {}", existing, text)
        };
        composer.update(cx, |input, cx| input.set_content(body, cx));
    }
}
