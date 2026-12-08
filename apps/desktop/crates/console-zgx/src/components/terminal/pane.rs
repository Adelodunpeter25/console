//! The terminal pane view: a compact header over the zgx terminal, ported from
//! `console-ui/src/terminal/terminal_view/mod.rs`. Grid painting, keyboard
//! encoding, mouse reporting and selection live in the zgx `Terminal`, so the
//! GPUI canvas/selection/input files collapse into this pane.

use zgx::{
    compose::{Context, View, prelude::*},
    reactive::Signal,
    terminal::{Terminal, TerminalOptions, TerminalState, terminal},
    theme::token,
};

use crate::icons::{IconName, app_icon};

/// A terminal session with a compact header.
pub struct TerminalPane {
    term: Terminal,
    title: Signal<String>,
    pwd: Signal<String>,
    process: Signal<String>,
}

fn status_of(state: &TerminalState) -> String {
    if let Some(code) = state.exited {
        return format!("exited {code}");
    }
    if !state.process.is_empty() {
        return state.process.clone();
    }
    state
        .status
        .as_ref()
        .and_then(|status| {
            status
                .title
                .clone()
                .or_else(|| status.app.clone())
                .or_else(|| Some(status.state.name().into()))
        })
        .unwrap_or_default()
}

impl TerminalPane {
    pub fn new(cx: &mut Context, options: TerminalOptions) -> Self {
        let term = Terminal::new(&cx.runtime(), options);
        let state = term.state();
        let initial = state.with_untracked(Clone::clone);
        let initial_status = status_of(&initial);
        let title = cx.state(initial.title);
        let pwd = cx.state(initial.pwd);
        let process = cx.state(initial_status);
        let (title_text, pwd_text, process_text) = (title.clone(), pwd.clone(), process.clone());
        cx.retain(cx.runtime().effect(move || {
            let state = state.get();
            let next_status = status_of(&state);
            title_text.set(state.title);
            pwd_text.set(state.pwd);
            process_text.set(next_status);
        }));
        Self {
            term,
            title,
            pwd,
            process,
        }
    }

    pub fn view(&self) -> View {
        let title = self.title.clone();
        let pwd = self.pwd.clone();
        let process = self.process.clone();
        let close = self.term.clone();

        column()
            .w_full()
            .h_full()
            .items_stretch()
            .bg(token("console.canvas"))
            .child(
                row()
                    .h(28.)
                    .shrink_0()
                    .px(8.)
                    .gap(6.)
                    .items_center()
                    .bg(token("console.surface"))
                    .text_size(12.)
                    .text_color(token("console.text_secondary"))
                    .child(app_icon(IconName::Terminal, 13.))
                    .child(
                        text_signal({
                            let title = title.clone();
                            move || {
                                let title = title.get();
                                if title.is_empty() {
                                    "Terminal".into()
                                } else {
                                    title
                                }
                            }
                        })
                        .grow()
                        .min_w(0.)
                        .truncate()
                        .text_color(token("console.text")),
                    )
                    .child(
                        text_signal(move || {
                            let status = process.get();
                            if !status.is_empty() {
                                return status;
                            }
                            let pwd = pwd.get();
                            pwd.rsplit('/').next().unwrap_or("").to_owned()
                        })
                        .shrink_0()
                        .truncate()
                        .text_color(token("console.text_tertiary")),
                    )
                    .child(
                        row()
                            .w(18.)
                            .h(18.)
                            .shrink_0()
                            .rounded(4.)
                            .items_center()
                            .justify_center()
                            .tooltip("Close terminal")
                            .text_color(token("console.text_tertiary"))
                            .hover(|style| {
                                style
                                    .bg(token("console.overlay"))
                                    .text_color(token("console.text"))
                            })
                            .child(app_icon(IconName::Close, 10.))
                            .on_click(move || close.close()),
                    ),
            )
            .child(terminal(&self.term).grow().min_h(0.))
    }
}

/// Grid size that fits a viewport, ported from `console-ui`'s `estimate_size`.
/// The canvas renderer measures real font metrics; without a live text system
/// this keeps the same 0.62 / 1.35 aspect heuristics.
/// Grid size that fits a viewport, ported from `console-ui`'s `estimate_size`.
/// The canvas renderer measures real font metrics; without a live text system
/// this keeps the same 0.62 / 1.35 aspect heuristics.
#[must_use]
pub fn estimate_size(width: f32, height: f32, font_size: f32) -> (u16, u16) {
    let cols = (width / (font_size * 0.62)).floor() as u16;
    let rows = (height / (font_size * 1.35)).floor() as u16;
    (cols.max(20), rows.max(5))
}
