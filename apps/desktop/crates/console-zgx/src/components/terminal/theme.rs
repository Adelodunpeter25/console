//! Ghostty-inspired terminal palette, ported from
//! `console-ui/src/terminal/theme.rs`.

use zgx::{
    scene::Color,
    terminal::{Terminal, TerminalColors},
};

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
    Color((value >> 16) as u8, (value >> 8) as u8, value as u8, 0xFF)
}

fn rgba(value: u32, alpha: u8) -> Color {
    Color((value >> 16) as u8, (value >> 8) as u8, value as u8, alpha)
}
