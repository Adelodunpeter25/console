use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use crate::icons::{IconName, app_icon};

const ROW_HEIGHT: f32 = 36.0;
const ROW_PADDING_X: f32 = 6.0;
const ROW_RADIUS: f32 = 6.0;
pub const ROW_GAP: f32 = 6.0;
pub const STATUS_SLOT: f32 = 16.0;
const TITLE_SIZE: f32 = 13.5;

/// The row shell: fixed height, highlight when active or hovered, children
/// laid out left to right.
pub fn row_container(id: String, is_active: bool) -> View {
    div()
        .id(id)
        .w_full()
        .min_w(0.)
        .min_h(ROW_HEIGHT)
        .py(6.)
        .px(ROW_PADDING_X)
        .rounded(ROW_RADIUS)
        .flex()
        .flex_row()
        .justify_start()
        .items_center()
        .gap_x(ROW_GAP)
        .when(is_active, |style| style.bg(token("console.sidebar_item")))
        .when(!is_active, |style| {
            style.hover(|hover| hover.bg(token("console.sidebar_item")))
        })
}

/// Fixed-width leading slot. Empty on rows with no status, so titles stay
/// aligned with rows that show one.
pub fn status_slot() -> View {
    row()
        .w(STATUS_SLOT)
        .h(STATUS_SLOT)
        .shrink_0()
        .items_center()
        .justify_center()
}

/// The title text box. One weight for both states: a heavier selected weight
/// is wider, so the title would reflow and look larger on selection.
pub fn title_label(is_active: bool) -> View {
    div()
        .grow()
        .min_w(0.)
        .truncate()
        .text_size(TITLE_SIZE)
        .text_color(if is_active {
            token("console.text")
        } else {
            token("console.text_tertiary")
        })
}

/// The pencil marker shown next to a title when the chat has an unsent draft.
pub fn draft_badge(id: String) -> View {
    row()
        .id(id)
        .w(STATUS_SLOT)
        .h(STATUS_SLOT)
        .shrink_0()
        .items_center()
        .justify_center()
        .tooltip("Unsent draft")
        .child(app_icon(IconName::Pencil, 12.))
}

/// Marker shown next to a title when the chat has an active automation or
/// webhook.
pub fn scheduled_badge(id: String, has_automation: bool, has_webhook: bool) -> View {
    let (icon, tip) = match (has_automation, has_webhook) {
        (true, true) => (IconName::Calendar, "Active automation & webhook"),
        (true, false) => (IconName::Calendar, "Scheduled automation"),
        (false, true) => (IconName::Zap, "Active webhook subscription"),
        (false, false) => (IconName::Calendar, ""),
    };
    row()
        .id(id)
        .w(STATUS_SLOT)
        .h(STATUS_SLOT)
        .shrink_0()
        .items_center()
        .justify_center()
        .tooltip(tip)
        .text_color(token("console.accent"))
        .child(app_icon(icon, 12.))
}

/// What a chat's second line shows: the server it lives on, when there is one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionRowMeta {
    pub host: Option<String>,
}
