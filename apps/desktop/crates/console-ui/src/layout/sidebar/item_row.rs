//! Shared anatomy of a single-line sidebar row, used by session and draft
//! items so their height, padding, status slot and title style cannot drift.

use gpui::{
    Div, ElementId, FontWeight, InteractiveElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};

use crate::primitives::tooltip::Tooltip;
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

const ROW_HEIGHT: f32 = 36.0;
const ROW_PADDING_X: f32 = 6.0;
const ROW_RADIUS: f32 = 6.0;
const ROW_GAP: f32 = 6.0;
const STATUS_SLOT: f32 = 16.0;
const TITLE_SIZE: f32 = 13.5;

/// The row shell: fixed height, highlight when active or hovered, children laid
/// out left to right.
pub fn row_container(id: ElementId, is_active: bool, theme: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .h(px(ROW_HEIGHT))
        .px(px(ROW_PADDING_X))
        .rounded(px(ROW_RADIUS))
        .cursor_default()
        .flex()
        .flex_row()
        .items_center()
        .gap_x(px(ROW_GAP))
        .when(is_active, |s| s.bg(theme.sidebar_item_background))
        .when(!is_active, |s| {
            s.hover(|h| h.bg(theme.sidebar_item_background))
        })
}

/// Fixed-width leading slot. Empty on rows with no status, so titles stay
/// aligned with rows that show one.
pub fn status_slot() -> Div {
    div()
        .size(px(STATUS_SLOT))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
}

/// The title text box. One weight for both states: a heavier selected weight is
/// wider, so the title would reflow and look larger on selection.
pub fn title_label(is_active: bool, theme: Theme) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_size(px(TITLE_SIZE))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if is_active {
            theme.text
        } else {
            theme.text_tertiary
        })
}

/// The pencil marker shown next to a title when the chat has an unsent draft.
pub fn draft_badge(id: ElementId, theme: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(STATUS_SLOT))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .tooltip(Tooltip::text("Unsent draft"))
        .child(app_icon(IconName::Pencil, 12.0, theme.text_tertiary))
}

/// Marker shown next to a title when the chat has an active automation or webhook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostBadgeInfo {
    pub label: String,
    pub show_label: bool,
    /// Local-host chats carry their name for the hover card only.
    pub in_row: bool,
}

pub fn host_badge(id: ElementId, badge: &HostBadgeInfo, theme: Theme) -> Stateful<Div> {
    let label = badge.label.clone();
    div()
        .id(id)
        .flex_none()
        .max_w(px(88.0))
        .px(px(4.0))
        .py(px(1.0))
        .rounded(px(4.0))
        .bg(theme.overlay)
        .flex()
        .items_center()
        .gap_x(px(3.0))
        .tooltip(Tooltip::text(label.clone()))
        .child(app_icon(IconName::Server, 10.0, theme.accent))
        .when(badge.show_label, |el| {
            el.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(10.5))
                    .text_color(theme.text_secondary)
                    .child(label),
            )
        })
}

pub fn scheduled_badge(
    id: ElementId,
    has_automation: bool,
    has_webhook: bool,
    theme: Theme,
) -> Stateful<Div> {
    let (icon, tip) = match (has_automation, has_webhook) {
        (true, true) => (IconName::Calendar, "Active automation & webhook"),
        (true, false) => (IconName::Calendar, "Scheduled automation"),
        (false, true) => (IconName::Zap, "Active webhook subscription"),
        (false, false) => (IconName::Calendar, ""),
    };
    div()
        .id(id)
        .size(px(STATUS_SLOT))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .tooltip(Tooltip::text(tip))
        .child(app_icon(icon, 12.0, theme.accent))
}
