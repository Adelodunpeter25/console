//! Shared icon helpers and small composed primitives: provider hues and
//! marks, status colours, tool-call glyphs, and the two inline triggers.

use zgx::{
    compose::{View, prelude::*},
    scene::Color,
    theme::{ColorToken, tok, token},
};

use console_core::ToolCall;

use super::ct;
use crate::icons::{FileTypeIcon, IconName, app_icon};

/// A monochrome icon from the embedded set, tinted via the parent's text
/// colour (zgx SVGs read `currentColor`, so the GPUI `color` argument is gone:
/// set `.text_color(..)` on the wrapper instead).
pub fn icon(name: IconName, size: f32) -> View {
    app_icon(name, size)
}

/// Brand hue for each provider. Gap: GPUI picked the neutral branch from
/// `theme.is_dark`; zgx keeps that off this module, so the neutral is fixed
/// mid-grey and a caller that cares can colour it itself.
pub fn provider_color(provider: &str) -> Color {
    match provider {
        "antigravity" => Color(0xE2, 0x79, 0x5B, 255),
        "claude" | "anthropic" => Color(0xD9, 0x77, 0x57, 255),
        "deepseek" => Color(0x4D, 0x6B, 0xFE, 255),
        _ => Color(0x8A, 0x8A, 0x8A, 255),
    }
}

/// Recognizable provider marks, falling back to the generic bot.
pub fn provider_icon(provider: &str) -> IconName {
    IconName::provider(provider)
}

/// Map a status to its colour token.
pub fn status_color(status: &str) -> ColorToken {
    match status {
        "idle" => ct(token("console.text_ghost")),
        "working" => ct(token("console.accent")),
        "needs_attention" => ct(token("console.badge")),
        "done" => ct(token("console.success")),
        _ => ct(token("console.text_ghost")),
    }
}

/// Map a tool call to its glyph via the server-classified icon key
/// (tools.ToolIconKey, classify.go). Old sessions predating
/// classification (no icon key) fall back to the generic wrench.
pub fn activity_icon_for_call(call: &ToolCall) -> IconName {
    icon_from_key(call.icon.as_deref().unwrap_or(""))
}

fn icon_from_key(key: &str) -> IconName {
    match key {
        "sparkle" => IconName::Sparkle,
        "terminal" => IconName::Terminal,
        "code" => IconName::FileType(FileTypeIcon::Javascript),
        "pencil" => IconName::Pencil,
        "file" => IconName::File,
        "folder" => IconName::Folder,
        "search" => IconName::Search,
        "globe" => IconName::Globe,
        "computer" => IconName::Computer,
        "chart" => IconName::ChartColumn,
        "list" => IconName::List,
        "memory" => IconName::MemoryStick,
        "package" => IconName::Package,
        _ => IconName::Wrench,
    }
}

/// A compact chip used as a dropdown-menu trigger.
#[derive(Clone)]
pub struct MenuChip {
    icon: Option<IconName>,
    label: String,
    caret: bool,
    outlined: bool,
    selected: bool,
    disabled: bool,
    height: Option<f32>,
    background: Option<ColorToken>,
}

impl MenuChip {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            icon: None,
            label: label.into(),
            caret: true,
            outlined: false,
            selected: false,
            disabled: false,
            height: None,
            background: None,
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn background(mut self, background: ColorToken) -> Self {
        self.background = Some(background);
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn outlined(mut self) -> Self {
        self.outlined = true;
        self
    }

    pub fn caret(mut self, caret: bool) -> Self {
        self.caret = caret;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn view(self) -> View {
        let mut chip = div()
            .h(self
                .height
                .unwrap_or(if self.outlined { 30.0 } else { 24.0 }))
            .px(if self.outlined { 10.0 } else { 7.0 })
            .rounded(if self.outlined { 7.0 } else { 6.0 })
            .gap(6.)
            .items_center()
            .text_size(11.5)
            .line_height(14.)
            .cursor(Cursor::Default)
            .focus(|style| style.border_1().border_color(token("console.accent")));
        if self.outlined {
            chip = chip.border_1().border_color(tok::BORDER_STRONG).bg(self
                .background
                .unwrap_or_else(|| ct(token("console.raised"))));
        }
        if self.selected {
            chip = chip.bg(token("console.overlay"));
        }
        if !self.disabled {
            chip = chip.hover(|style| style.bg(token("console.overlay")));
        }
        if self.disabled {
            chip = chip.opacity(0.7);
        }
        if let Some(icon) = self.icon {
            chip = chip.child(app_icon(icon, 10.5));
        }
        chip = chip.child(
            div()
                .min_w(0.)
                .truncate()
                .text_color(token("console.text_secondary"))
                .child(self.label),
        );
        if self.caret {
            chip = chip.child(app_icon(IconName::ChevronDown, 9.));
        }
        chip
    }
}

/// Inline link-like dropdown trigger for project name selectors.
#[derive(Clone)]
pub struct ProjectNameSelector {
    label: String,
    selected: bool,
}

impl ProjectNameSelector {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            selected: false,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn view(self) -> View {
        let underline_color = if self.selected {
            token("console.text_secondary")
        } else {
            token("console.text_tertiary")
        };
        // The underline: GPUI drew a dashed line from a canvas pinned over
        // the label; a canvas brush takes no token in zgx, so the port draws
        // a solid hairline that still follows the theme.
        div()
            .relative()
            .shrink_0()
            .cursor(Cursor::Default)
            .focus(|style| style.border_1().border_color(token("console.accent")))
            .child(self.label)
            .child(
                // GPUI drew a dashed underline from a canvas; a canvas brush
                // takes no token in zgx, so the port draws a solid hairline
                // that still follows the theme.
                div()
                    .absolute()
                    .left(0.)
                    .bottom(0.)
                    .w_full()
                    .h(1.)
                    .bg(underline_color),
            )
    }
}
