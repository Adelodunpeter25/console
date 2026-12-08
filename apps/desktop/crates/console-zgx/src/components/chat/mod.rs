//! Chat transcript components ported from the GPUI console-ui crate
//! (`apps/desktop/crates/console-ui/src/chat/`) to the zgx compose grammar.
//!
//! The module tree mirrors the GPUI source: one module per file, with the same
//! component names, layout, and behaviour. API gaps versus the GPUI originals
//! are noted in the module that owns the affected component:
//! - no image decoding yet (`image.rs`, `message_bubble.rs`),
//! - no group hover, pulse/spin motion, or send animation (`message_bubble.rs`,
//!   `working_indicator.rs`, `toolcalls.rs`, `row.rs`),
//! - no scrollable/occludable sub-views or anchored hover popovers
//!   (`toolcalls.rs`, `diff_popover.rs`, `cite_overlay.rs`, `scroll_controls.rs`),
//! - no `console-shared` diff parser, so edit rows show raw diff text
//!   (`toolcalls.rs`).
//!
//! The theme token names and the small text/icon/time helpers that GPUI kept in
//! its crate-wide `theme`, `primitives`, and `utils` modules live here, since
//! chat is the only zgx consumer.

use zgx::compose::{View, prelude::*};

use crate::icons::{FileTypeIcon, IconName, app_icon};

pub mod change_chips;
pub mod cite_overlay;
pub mod diff_popover;
pub mod image;
pub mod interaction_card;
pub mod markdown_helpers;
pub mod message_bubble;
pub mod row;
pub mod scroll_controls;
pub mod thinking_block;
pub mod toolcalls;
pub mod turn_changes;
pub mod working_indicator;

pub use cite_overlay::cite_popup;
pub use change_chips::{
    ChangesSummary, OpenChangeHandler, ToggleChangesHandler, TurnChange, TurnChanges,
    turn_change_chips,
};
pub use image::PreviewImageHandler;
pub use interaction_card::QuestionInteractionCard;
pub use markdown_helpers::{
    render_compact_markdown, render_markdown_text, render_selectable_markdown,
};
pub use message_bubble::{
    AssistantMessageBubble, ContentPart, CopyHandler, ForkHandler, UserMessageBubble,
};
pub use row::{
    TranscriptRowState, empty_state, render_wake_divider, send_rise_offset, transcript_row,
    transcript_row_container, working_row,
};
pub use scroll_controls::{
    PROMPT_POPUP_MAX_ROWS, PROMPT_ROW_HEIGHT, prompt_row, scroll_controls_pill,
};
pub use thinking_block::ThinkingBlock;
pub use toolcalls::{
    OnToolCallsAction, ToolCallChange, ToolCalls, ToolCallsAction, ToolCallsState, elapsed_seconds,
};
pub use turn_changes::{
    adopt_user_ids, group_turn_changes, rows_with_turn_changes, turn_changes_for_turn,
};
pub use working_indicator::WorkingIndicator;

pub(crate) const TEXT: &str = "console.text";
pub(crate) const TEXT_SECONDARY: &str = "console.text_secondary";
pub(crate) const TEXT_TERTIARY: &str = "console.text_tertiary";
pub(crate) const TEXT_GHOST: &str = "console.text_ghost";
pub(crate) const BORDER: &str = "console.border";
pub(crate) const OVERLAY: &str = "console.overlay";
pub(crate) const OVERLAY_STRONG: &str = "console.overlay_strong";
pub(crate) const SURFACE: &str = "console.surface";
pub(crate) const RAISED: &str = "console.raised";
pub(crate) const ACCENT: &str = "console.accent";
pub(crate) const SUCCESS: &str = "console.success";
/// The GPUI theme's `danger`; the zgx palette exposes the badge tone instead.
pub(crate) const DANGER: &str = "console.badge";
/// The GPUI theme's user bubble fill; the zgx palette has no dedicated token.
pub(crate) const USER_BUBBLE: &str = "console.surface";

pub(crate) const FONT_MONO: FontFamily = FontFamily::Monospace;

// ---------------------------------------------------------------------------
// Small helpers (console-ui's `utils::time` and `primitives::file_icons`)
// ---------------------------------------------------------------------------

/// `console_shared::path::base_name`: basename of a path, both separators.
pub(crate) fn base_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

/// Multicolour file-type icon for a filename or path, falling back to the
/// plain file mark for extensions this build does not ship.
pub(crate) fn file_type_icon(path: &str, size: f32) -> View {
    let name = base_name(path);
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    let icon = FileTypeIcon::from_key(&extension).unwrap_or(FileTypeIcon::File);
    app_icon(IconName::FileType(icon), size)
}

/// Compact selector label (`#id`, `tag.class:pseudo`) for an element
/// annotation, mirroring `console_shared::format::format_selector_label`.
pub(crate) fn format_selector_label(selector: &str) -> String {
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let leaf = trimmed
        .rsplit_once(['>', '+', '~', ' '])
        .map(|(_, last)| last.trim())
        .unwrap_or(trimmed);
    if leaf.starts_with('#') {
        return leaf.to_owned();
    }
    let (base_and_classes, pseudo) = match leaf.split_once(':') {
        Some((base, pseudo)) => (base, Some(pseudo)),
        None => (leaf, None),
    };
    let mut parts = base_and_classes.split('.');
    let tag = parts.next().unwrap_or_default();
    let first_class = parts.next();
    let mut out = tag.to_owned();
    if let Some(class) = first_class.filter(|class| !class.is_empty()) {
        out.push('.');
        out.push_str(class);
    }
    if let Some(pseudo) = pseudo {
        out.push(':');
        out.push_str(pseudo);
    }
    out
}

/// Human label for one browser element annotation, matching the GPUI chip:
/// `<Component /> • source`, falling back to the selector.
pub(crate) fn annotation_label(annotation: &console_core::BrowserElementAnnotation) -> String {
    let label = match (&annotation.component_name, &annotation.source_location) {
        (Some(component), Some(source)) => format!("<{component} />  •  {source}"),
        (Some(component), None) => format!("<{component} />"),
        (None, Some(source)) => source.clone(),
        (None, None) => format_selector_label(&annotation.selector),
    };
    let comment = annotation.user_comment.trim().to_owned();
    if comment.is_empty() {
        label
    } else {
        format!("{label}  \u{201c}{comment}\u{201d}")
    }
}

/// Seconds since the unix epoch, accepting both second and millisecond stamps.
pub(crate) fn normalize_unix_timestamp(timestamp: i64) -> Option<i64> {
    if timestamp <= 0 {
        return None;
    }
    Some(if timestamp > 10_000_000_000 {
        timestamp / 1000
    } else {
        timestamp
    })
}

/// Compact live-elapsed label: "37s", "1m 5s", "1h 2m".
pub(crate) fn format_working_elapsed(seconds: u64) -> String {
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3_599 => {
            let minutes = seconds / 60;
            match seconds % 60 {
                0 => format!("{minutes}m"),
                rest => format!("{minutes}m {rest}s"),
            }
        }
        _ => {
            let hours = seconds / 3_600;
            match (seconds % 3_600) / 60 {
                0 => format!("{hours}h"),
                minutes => format!("{hours}h {minutes}m"),
            }
        }
    }
}

/// `HH:MM` wall-clock label for a message timestamp (UTC — zgx compose has no
/// local-timezone helper in scope here).
pub(crate) fn format_message_time(timestamp: Option<i64>) -> Option<String> {
    let timestamp = normalize_unix_timestamp(timestamp?)?;
    let time_of_day = timestamp.rem_euclid(86_400);
    let (hours, minutes) = (time_of_day / 3_600, (time_of_day % 3_600) / 60);
    Some(format!("{hours:02}:{minutes:02}"))
}

/// Server-computed output throughput label; `None` hides the metric.
pub(crate) fn format_tokens_per_second(tok_per_sec: Option<f64>) -> Option<String> {
    tok_per_sec
        .filter(|value| *value > 0.0)
        .map(|value| format!("{value:.1} tok/s"))
}
