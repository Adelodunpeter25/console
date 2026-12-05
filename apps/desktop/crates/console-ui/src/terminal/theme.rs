use gpui::{Hsla, rgb};

use crate::theme::Theme;

/// Ghostty-inspired dark/light palette for the desktop terminal.
/// Mirrors `apps/mobile/modules/console-terminal/src/terminal-theme.ts` but
/// as `Hsla` values for GPUI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerminalTheme {
    pub background: Hsla,
    pub foreground: Hsla,
    pub cursor: Hsla,
    pub cursor_text: Hsla,
    pub selection: Hsla,
    pub black: Hsla,
    pub red: Hsla,
    pub green: Hsla,
    pub yellow: Hsla,
    pub blue: Hsla,
    pub magenta: Hsla,
    pub cyan: Hsla,
    pub white: Hsla,
    pub bright_black: Hsla,
    pub bright_red: Hsla,
    pub bright_green: Hsla,
    pub bright_yellow: Hsla,
    pub bright_blue: Hsla,
    pub bright_magenta: Hsla,
    pub bright_cyan: Hsla,
    pub bright_white: Hsla,
}

impl TerminalTheme {
    pub fn dark() -> Self {
        Self {
            background: rgb(0x000000).into(),
            foreground: rgb(0xe4e4e7).into(),
            cursor: rgb(0xffffff).into(),
            cursor_text: rgb(0x000000).into(),
            selection: hsla(240.0 / 360.0, 0.06, 0.20, 0.6),
            black: rgb(0x1a1a1e).into(),
            red: rgb(0xef4444).into(),
            green: rgb(0x22c55e).into(),
            yellow: rgb(0xeab308).into(),
            blue: rgb(0x3b82f6).into(),
            magenta: rgb(0xa855f7).into(),
            cyan: rgb(0x06b6d4).into(),
            white: rgb(0xe4e4e7).into(),
            bright_black: rgb(0x52525b).into(),
            bright_red: rgb(0xf87171).into(),
            bright_green: rgb(0x4ade80).into(),
            bright_yellow: rgb(0xfacc15).into(),
            bright_blue: rgb(0x60a5fa).into(),
            bright_magenta: rgb(0xc084fc).into(),
            bright_cyan: rgb(0x22d3ee).into(),
            bright_white: rgb(0xf4f4f5).into(),
        }
    }

    /// Counterpart to `dark()` for light app themes: dark ink on the app's
    /// terminal surface, with ANSI colors dark enough to read on light.
    pub fn light() -> Self {
        Self {
            background: rgb(0xffffff).into(),
            foreground: rgb(0x242424).into(),
            cursor: rgb(0x111111).into(),
            cursor_text: rgb(0xffffff).into(),
            selection: hsla(211.0 / 360.0, 1.0, 0.50, 0.35),
            black: rgb(0xf3f4f6).into(),
            red: rgb(0xb91c1c).into(),
            green: rgb(0x15803d).into(),
            yellow: rgb(0xa16207).into(),
            blue: rgb(0x1d4ed8).into(),
            magenta: rgb(0x9333ea).into(),
            cyan: rgb(0x0e7490).into(),
            white: rgb(0x52525b).into(),
            bright_black: rgb(0xa1a1aa).into(),
            bright_red: rgb(0xdc2626).into(),
            bright_green: rgb(0x16a34a).into(),
            bright_yellow: rgb(0xca8a04).into(),
            bright_blue: rgb(0x2563eb).into(),
            bright_magenta: rgb(0xc026d3).into(),
            bright_cyan: rgb(0x0891b2).into(),
            bright_white: rgb(0x18181b).into(),
        }
    }

    /// Map from the app theme's terminal surface when available.
    pub fn from_app_theme(theme: &Theme) -> Self {
        let mut t = if theme.is_dark {
            Self::dark()
        } else {
            Self::light()
        };
        // Keep the terminal background in sync with the app's terminal token
        t.background = theme.terminal;
        t
    }
}

fn hsla(h: f32, s: f32, l: f32, a: f32) -> Hsla {
    gpui::hsla(h, s, l, a)
}
