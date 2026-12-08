//! Ported from GPUI `console-ui/src/terminal/`: the terminal pane view, the
//! Ghostty-inspired colour palette, size estimation, and the paste/drop input
//! helpers. Grid painting, keyboard encoding and selection live in the `zgx`
//! terminal itself, so the canvas/selection/input GPUI files collapse into
//! [`TerminalPane`] plus these helpers.

use zgx::{
    compose::{Context, View, prelude::*},
    reactive::Signal,
    scene::Color,
    terminal::{Terminal, TerminalColors, TerminalOptions, TerminalState, terminal},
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

/// Ghostty-inspired dark/light palette for the terminal, ported from
/// `console-ui/src/terminal/theme.rs`. zgx terminals read `terminal.*` theme
/// tokens by default; apply a palette over one with [`TerminalPalette::apply`]
/// when the app wants its own colours instead.
#[derive(Clone, Copy, Debug)]
pub struct TerminalPalette {
    pub background: Color,
    pub foreground: Color,
    pub cursor: Color,
    pub cursor_text: Color,
    pub selection: Color,
    pub ansi: [Color; 16],
}

impl TerminalPalette {
    pub fn dark() -> Self {
        Self {
            background: rgb(0x000000),
            foreground: rgb(0xE4E4E7),
            cursor: rgb(0xFFFFFF),
            cursor_text: rgb(0x000000),
            selection: rgba(0xE4E4E7, 0x66),
            ansi: [
                rgb(0x1A1A1E),
                rgb(0xEF4444),
                rgb(0x22C55E),
                rgb(0xEAB308),
                rgb(0x3B82F6),
                rgb(0xA855F7),
                rgb(0x06B6D4),
                rgb(0xE4E4E7),
                rgb(0x52525B),
                rgb(0xF87171),
                rgb(0x4ADE80),
                rgb(0xFACC15),
                rgb(0x60A5FA),
                rgb(0xC084FC),
                rgb(0x22D3EE),
                rgb(0xF4F4F5),
            ],
        }
    }

    /// Counterpart to `dark()` for light app themes: dark ink on the app's
    /// terminal surface, with ANSI colours dark enough to read on light.
    pub fn light() -> Self {
        Self {
            background: rgb(0xFFFFFF),
            foreground: rgb(0x242424),
            cursor: rgb(0x111111),
            cursor_text: rgb(0xFFFFFF),
            selection: rgba(0x1D4ED8, 0x59),
            ansi: [
                rgb(0xF3F4F6),
                rgb(0xB91C1C),
                rgb(0x15803D),
                rgb(0xA16207),
                rgb(0x1D4ED8),
                rgb(0x9333EA),
                rgb(0x0E7490),
                rgb(0x52525B),
                rgb(0xA1A1AA),
                rgb(0xDC2626),
                rgb(0x16A34A),
                rgb(0xCA8A04),
                rgb(0x2563EB),
                rgb(0xC026D3),
                rgb(0x0891B2),
                rgb(0x18181B),
            ],
        }
    }

    /// As zgx [`TerminalColors`]: every field set, selection text left to the
    /// terminal's own contrast handling.
    pub fn to_colors(self) -> TerminalColors {
        TerminalColors {
            foreground: Some(self.foreground),
            background: Some(self.background),
            cursor: Some(self.cursor),
            cursor_text: Some(self.cursor_text),
            selection_background: Some(self.selection),
            selection_foreground: None,
            ansi: self.ansi.map(Some),
        }
    }

    /// Apply the palette to a terminal immediately.
    pub fn apply(self, term: &Terminal) {
        term.set_colors(self.to_colors());
    }
}

fn rgb(value: u32) -> Color {
    Color(
        (value >> 16) as u8,
        (value >> 8) as u8,
        value as u8,
        0xFF,
    )
}

fn rgba(value: u32, alpha: u8) -> Color {
    Color(
        (value >> 16) as u8,
        (value >> 8) as u8,
        value as u8,
        alpha,
    )
}

/// Grid size that fits a viewport, ported from `console-ui`'s `estimate_size`.
/// The canvas renderer measures real font metrics; without a live text system
/// this keeps the same 0.62 / 1.35 aspect heuristics.
#[must_use]
pub fn estimate_size(width: f32, height: f32, font_size: f32) -> (u16, u16) {
    let cols = (width / (font_size * 0.62)).floor() as u16;
    let rows = (height / (font_size * 1.35)).floor() as u16;
    (cols.max(20), rows.max(5))
}

/// Quote a path for pasting into a shell: `'...'` with embedded quotes
/// escaped. Ported from `console-ui/src/terminal/input.rs`.
#[must_use]
pub fn shell_quote_path(path: &std::path::Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Dropped files become space-joined quoted paths plus a trailing space,
/// ready to type at the prompt. Send the result with [`Terminal::input`].
#[must_use]
pub fn dropped_paths_input(paths: &[std::path::PathBuf]) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let mut text = paths
        .iter()
        .map(|p| shell_quote_path(p))
        .collect::<Vec<_>>()
        .join(" ");
    text.push(' ');
    Some(text)
}

/// Bracketed-paste framing for plain text, when the shell opted in. Send the
/// result with [`Terminal::paste`], which already frames when the program
/// asked for it; this helper is for hosts that bypass it.
#[must_use]
pub fn bracketed_paste(text: &str) -> String {
    format!("\x1b[200~{text}\x1b[201~")
}

/// Placeholder extra-keys bar, ported from `extra_keys.rs`: desktop has a
/// physical keyboard, so this stays a stub kept for parity experiments and is
/// not shown in the app.
#[must_use]
pub fn extra_keys_bar() -> View {
    row()
        .w_full()
        .items_center()
        .gap(6.)
        .px(8.)
        .py(6.)
        .bg(token("console.canvas"))
        .border(1.)
        .border_color(token("console.border"))
        .text_size(11.)
        .text_color(token("console.text_ghost"))
        .child("Extra keys (desktop stub)")
}
