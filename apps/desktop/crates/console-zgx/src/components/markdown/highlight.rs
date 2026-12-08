//! Syntax highlighting types, ported from the GPUI `highlight.rs`.
//!
//! zgx's editor shows the GitHub-dark palette regardless of theme, so markdown
//! code blocks match it with fixed colors.

use std::ops::Range;

use zgx::scene::Color;

/// Token class mapping for styling code tokens, ported from the GPUI
/// `highlight.rs`. zgx's editor shows the GitHub-dark palette regardless of
/// theme, so the markdown code blocks match it with fixed colors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenClass {
    Keyword,
    Literal,
    String,
    Comment,
    Number,
    Type,
    Function,
    Meta,
    Added,
    Removed,
}

impl From<syntax::Capture> for TokenClass {
    fn from(capture: syntax::Capture) -> Self {
        match capture {
            syntax::Capture::Keyword => Self::Keyword,
            syntax::Capture::String => Self::String,
            syntax::Capture::Comment => Self::Comment,
            syntax::Capture::Number => Self::Number,
            syntax::Capture::Function => Self::Function,
            syntax::Capture::Type => Self::Type,
            syntax::Capture::Plain => Self::Literal,
        }
    }
}

pub(super) const fn github_color(red: u8, green: u8, blue: u8) -> Color {
    Color(red, green, blue, 0xFF)
}

/// One highlighted span, as byte offsets within one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub range: Range<usize>,
    pub class: TokenClass,
}

pub(super) fn capture_color(capture: syntax::Capture) -> Color {
    match capture {
        syntax::Capture::Keyword => github_color(0xFF, 0x7B, 0x72),
        syntax::Capture::String => github_color(0xA5, 0xD6, 0xFF),
        syntax::Capture::Comment => github_color(0x8B, 0x94, 0x9E),
        syntax::Capture::Number => github_color(0x79, 0xC0, 0xFF),
        syntax::Capture::Function => github_color(0xD2, 0xA8, 0xFF),
        syntax::Capture::Type => github_color(0xFF, 0xA6, 0x57),
        syntax::Capture::Plain => github_color(0xE6, 0xED, 0xF3),
    }
}
