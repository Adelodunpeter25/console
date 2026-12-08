//! Ported from GPUI `console-ui/src/chat/scroll_controls.rs`: the prompt jump
//! popup rows and the floating scroll pill. Compose has no overlay layer for
//! the popup itself yet, so the pill and its rows are exposed for the host
//! surface to place.

use std::rc::Rc;

use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::{BORDER, OVERLAY_STRONG, RAISED, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};

/// Row height of the prompt jump popup.
pub const PROMPT_ROW_HEIGHT: f32 = 34.0;
/// Maximum prompt rows visible in the popup before it scrolls.
pub const PROMPT_POPUP_MAX_ROWS: usize = 7;

/// One row in the prompt jump popup: preview text, and the age when the
/// prompt has a timestamp.
pub fn prompt_row(
    prompt_id: String,
    preview: String,
    created_at: i64,
    on_jump: impl Fn(usize) + 'static,
    from_end: usize,
) -> View {
    let mut row_view = row()
        .id(format!("prompt-jump-{prompt_id}"))
        .w_full()
        .h(PROMPT_ROW_HEIGHT)
        .gap(12.)
        .px(12.)
        .rounded(8.)
        .hover(|style| style.bg(token(OVERLAY_STRONG)))
        .on_click(move || on_jump(from_end))
        .child(
            text(preview)
                .grow()
                .min_w(0.)
                .truncate()
                .text_size(13.)
                .text_color(token(TEXT)),
        );
    if created_at > 0 {
        let age = format_time_ago(created_at);
        row_view = row_view.child(
            text(age)
                .shrink_0()
                .text_size(12.)
                .text_color(token(TEXT_TERTIARY)),
        );
    }
    row_view
}

/// "3m ago" / "2d ago" style label for a unix-seconds timestamp.
fn format_time_ago(timestamp: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or(0);
    let seconds = (now - timestamp).max(0);
    match seconds {
        0..=59 => "now".to_owned(),
        60..=3_599 => format!("{}m", seconds / 60),
        3_600..=86_399 => format!("{}h", seconds / 3_600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// The floating scroll pill: a prompt list button and, while scrolled away
/// from the tail, a scroll-to-bottom arrow. The GPUI version overlays the
/// popup layer itself; this build exposes the pill and popup rows and leaves
/// layering to the host surface.
pub fn scroll_controls_pill(
    has_prompts: bool,
    show_down: bool,
    on_prompts: Option<Rc<dyn Fn()>>,
    on_scroll_bottom: Option<Rc<dyn Fn()>>,
) -> View {
    let both = has_prompts && show_down;
    let mut pill = row()
        .gap(0.)
        .items_center()
        .overflow_hidden()
        .rounded(15.5)
        .border_1()
        .border_color(token(BORDER))
        .bg(token(RAISED));

    if has_prompts {
        let mut button = pill_button(IconName::List, "Jump to prompt", on_prompts);
        if both {
            button = button.rounded_corners(Corners {
                top_left: 14.5,
                bottom_left: 14.5,
                top_right: 0.,
                bottom_right: 0.,
            });
        }
        pill = pill.child(button);
    }
    if show_down {
        if has_prompts {
            pill = pill.child(div().w(1.).h(16.).shrink_0().bg(token(BORDER)));
        }
        let mut button = pill_button(IconName::ArrowDown, "Scroll to bottom", on_scroll_bottom);
        if both {
            button = button.rounded_corners(Corners {
                top_left: 0.,
                bottom_left: 0.,
                top_right: 14.5,
                bottom_right: 14.5,
            });
        }
        pill = pill.child(button);
    }
    pill
}

fn pill_button(icon: IconName, tip: &'static str, on_click: Option<Rc<dyn Fn()>>) -> View {
    row()
        .w(29.)
        .h(29.)
        .items_center()
        .justify_center()
        .tooltip(tip)
        .hover(|style| style.bg(token(OVERLAY_STRONG)))
        .on_click(move || {
            if let Some(on_click) = &on_click {
                on_click();
            }
        })
        .child(app_icon(icon, 14.).text_color(token(TEXT_SECONDARY)))
}
