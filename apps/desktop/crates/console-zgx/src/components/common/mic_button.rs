use super::*;

/// The distinct, mutually exclusive phases of the dictation control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MicPhase {
    /// False until STT credentials are configured.
    #[default]
    Disabled,
    /// Credentials configured and ready to record.
    Idle,
    /// A take is live with the elapsed seconds ticking.
    Recording { elapsed_secs: u32 },
    /// A finished take is being transcribed.
    Transcribing,
}

/// One frame of dictation state, mirrored from the app's STT flow.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct MicState {
    /// False until STT credentials are configured — the idle button is then
    /// disabled with a tooltip naming the fix.
    pub enabled: bool,
    /// A take is live: the stop control replaces the mic, with the elapsed
    /// label ticking.
    pub recording: bool,
    pub elapsed_secs: u32,
    /// A finished take is being transcribed: an inert spinner.
    pub transcribing: bool,
}

impl MicState {
    /// Resolve the current mutually-exclusive phase.
    pub fn phase(&self) -> MicPhase {
        if self.recording {
            MicPhase::Recording {
                elapsed_secs: self.elapsed_secs,
            }
        } else if self.transcribing {
            MicPhase::Transcribing
        } else if self.enabled {
            MicPhase::Idle
        } else {
            MicPhase::Disabled
        }
    }
}

/// The three-state mic control. `id_prefix` namespaces the element ids so the
/// docked composer ("btn") and the floating card ("floating") never collide.
pub fn mic_button(id_prefix: &str, state: MicState, on_toggle: Option<Action>) -> View {
    match state.phase() {
        MicPhase::Recording { elapsed_secs } => {
            let mut stop = row()
                .id(format!("{id_prefix}-mic-stop"))
                .items_center()
                .gap(4.)
                .p(4.)
                .rounded(6.)
                .bg(tinted(danger_rgb(), 0.16))
                .on_click({
                    let on_toggle = on_toggle.clone();
                    move || {
                        if let Some(on_toggle) = &on_toggle {
                            on_toggle();
                        }
                    }
                });
            stop = stop.child(app_icon(IconName::Stop, 13.)).child(
                text(format!("{}:{:02}", elapsed_secs / 60, elapsed_secs % 60))
                    .text_size(11.5)
                    .font_weight(500)
                    .text_color(danger()),
            );
            stop
        }
        MicPhase::Transcribing => row()
            .id(format!("{id_prefix}-mic-transcribing"))
            .p(5.)
            .rounded(6.)
            .text_color(token("console.text_tertiary"))
            .child(app_icon(IconName::LoaderCircle, 13.)),
        MicPhase::Idle => row()
            .id(format!("{id_prefix}-mic"))
            .p(5.)
            .rounded(6.)
            .hover(|style| style.bg(token("console.overlay")))
            .on_click({
                let on_toggle = on_toggle.clone();
                move || {
                    if let Some(on_toggle) = &on_toggle {
                        on_toggle();
                    }
                }
            })
            .text_color(token("console.text_tertiary"))
            .child(app_icon(IconName::Mic, 13.)),
        MicPhase::Disabled => row()
            .id(format!("{id_prefix}-mic"))
            .p(5.)
            .rounded(6.)
            .opacity(0.35)
            .tooltip("Set up Speech to Text in Settings › Providers")
            .text_color(token("console.text_tertiary"))
            .child(app_icon(IconName::Mic, 13.)),
    }
}
