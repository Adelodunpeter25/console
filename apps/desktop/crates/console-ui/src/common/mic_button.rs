//! The dictation mic button, shared by the docked composer and the floating
//! card so the two surfaces cannot drift apart. Purely presentational: the
//! caller owns the recording flow and hands in the live state plus the click
//! handler (the docked composer passes `None` where a click must be ignored,
//! e.g. mid-transcription).

use std::rc::Rc;

use gpui::{
    AnyElement, App, BorderStyle, Bounds, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, StatefulInteractiveElement, Styled, Window, canvas, div, point,
    prelude::FluentBuilder, px, quad, size,
};

use crate::primitives::tooltip::Tooltip;
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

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
#[derive(Clone, Debug, Default, PartialEq)]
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
    /// Rolling mic levels (0..1, newest last) for the live waveform. Kept
    /// after stop so transcribing shows it frozen; empty when idle.
    pub levels: Rc<[f32]>,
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

/// Bar width / gap of the waveform, in px.
const BAR_W: f32 = 2.6;
const BAR_GAP: f32 = 3.2;
/// Fixed waveform width in the toolbar: a flexible one would resize the
/// control every frame as bars scroll in.
const WAVE_WIDTH: f32 = 120.0;
const WAVE_HEIGHT: f32 = 28.0;

/// The live waveform strip: white mirrored bars on black, newest at the
/// right edge, tiny and dim in pauses. `dimmed` (transcribing) freezes it.
pub fn waveform(levels: Rc<[f32]>, dimmed: bool) -> AnyElement {
    div()
        .w(px(WAVE_WIDTH))
        .h(px(WAVE_HEIGHT))
        .rounded(px(8.0))
        .bg(gpui::rgb(0x050505))
        .overflow_hidden()
        .flex()
        .items_center()
        .px(px(8.0))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
                    let width = f32::from(bounds.size.width);
                    let height = f32::from(bounds.size.height);
                    if width <= 0.0 || height <= 0.0 {
                        return;
                    }
                    let slots = ((width / (BAR_W + BAR_GAP)).floor() as usize).max(1);
                    let start = levels.len().saturating_sub(slots);
                    let cy = f32::from(bounds.origin.y) + height / 2.0;
                    for slot in 0..slots {
                        let Some(&level) = levels.get(start + slot) else {
                            break;
                        };
                        let level = level.clamp(0.02, 1.0);
                        let bar_h = (level * (height - 3.0)).max(2.4);
                        let alpha = (0.22 + 0.78 * level) * if dimmed { 0.45 } else { 1.0 };
                        let x = f32::from(bounds.origin.x) + slot as f32 * (BAR_W + BAR_GAP);
                        window.paint_quad(quad(
                            Bounds::new(
                                point(px(x), px(cy - bar_h / 2.0)),
                                size(px(BAR_W), px(bar_h)),
                            ),
                            px(BAR_W / 2.0),
                            gpui::hsla(0.0, 0.0, 1.0, alpha),
                            px(0.0),
                            gpui::transparent_black(),
                            BorderStyle::default(),
                        ));
                    }
                },
            )
            .w_full()
            .h(px(20.0)),
        )
        .into_any_element()
}

/// The three-state mic control. `id_prefix` namespaces the element ids so the
/// docked composer ("btn") and the floating card ("floating") never collide.
pub fn mic_button(
    id_prefix: &str,
    state: MicState,
    on_toggle: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    on_cancel: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    theme: &Theme,
) -> AnyElement {
    let levels = state.levels.clone();
    match state.phase() {
        MicPhase::Recording { elapsed_secs } => {
            let on_toggle = on_toggle.clone();
            div()
                .id(format!("{id_prefix}-mic-recording"))
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .id(format!("{id_prefix}-mic-cancel"))
                        .size(px(22.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_default()
                        .hover(|style| style.bg(theme.overlay))
                        .on_click(move |_, window, cx| {
                            if let Some(on_cancel) = &on_cancel {
                                (on_cancel)(window, cx);
                            }
                        })
                        .child(app_icon(IconName::X, 10.0, theme.text_tertiary)),
                )
                .when(!levels.is_empty(), |el| {
                    el.child(waveform(levels.clone(), false))
                })
                .child(
                    div()
                        .id(format!("{id_prefix}-mic-stop"))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .p(px(4.0))
                        .rounded(px(6.0))
                        .bg(theme.danger_soft)
                        .cursor_default()
                        .hover(|style| style.opacity(0.8))
                        .on_click(move |_, window, cx| {
                            if let Some(on_toggle) = &on_toggle {
                                (on_toggle)(window, cx);
                            }
                        })
                        .child(app_icon(IconName::StopFilled, 13.0, theme.danger))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.danger)
                                .child(format!("{}:{:02}", elapsed_secs / 60, elapsed_secs % 60)),
                        ),
                )
                .into_any_element()
        }
        MicPhase::Transcribing => div()
            .id(format!("{id_prefix}-mic-transcribing"))
            .flex()
            .items_center()
            .gap(px(6.0))
            .when(!levels.is_empty(), |el| {
                el.child(waveform(levels.clone(), true))
            })
            .child(
                div()
                    .p(px(5.0))
                    .rounded(px(6.0))
                    .child(crate::primitives::motion::spin(
                        IconName::LoaderCircle,
                        13.0,
                        theme.text_tertiary,
                    )),
            )
            .into_any_element(),
        MicPhase::Idle => div()
            .id(format!("{id_prefix}-mic"))
            .p(px(5.0))
            .rounded(px(6.0))
            .cursor_default()
            .hover(|style| style.bg(theme.overlay))
            .on_click(move |_, window, cx| {
                if let Some(on_toggle) = &on_toggle {
                    (on_toggle)(window, cx);
                }
            })
            .child(app_icon(IconName::Mic, 13.0, theme.text_tertiary))
            .into_any_element(),
        MicPhase::Disabled => div()
            .id(format!("{id_prefix}-mic"))
            .p(px(5.0))
            .rounded(px(6.0))
            .opacity(0.35)
            .tooltip(Tooltip::text(
                "Set up Speech to Text in Settings › Providers",
            ))
            .child(app_icon(IconName::Mic, 13.0, theme.text_tertiary))
            .into_any_element(),
    }
}
