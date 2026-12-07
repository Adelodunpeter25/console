use zgx::{compose::prelude::*, theme::token};

use crate::icons::{IconName, app_icon};

pub const ROW_HEIGHT: f32 = 48.;
pub const ROW_PADDING_X: f32 = 6.;
pub const ROW_RADIUS: f32 = 6.;
pub const ROW_GAP: f32 = 6.;
pub const STATUS_SLOT: f32 = 16.;
pub const TITLE_SIZE: f32 = 13.5;

pub fn row_container(id: String, mut active: impl FnMut() -> bool + 'static) -> View {
    row()
        .id(id)
        .w_full()
        .min_w(0.)
        .h(ROW_HEIGHT)
        .py(6.)
        .px(ROW_PADDING_X)
        .rounded(ROW_RADIUS)
        .items_center()
        .gap(ROW_GAP)
        .reactive_style(move || {
            Styles::new().bg(if active() {
                token("console.sidebar_item")
            } else {
                token("console.sidebar")
            })
        })
        .hover(|style| style.bg(token("console.sidebar_item")))
}

pub fn status_slot() -> View {
    row()
        .w(STATUS_SLOT)
        .h(STATUS_SLOT)
        .shrink_0()
        .items_center()
        .justify_center()
}

pub fn title_label(title: String, mut active: impl FnMut() -> bool + 'static) -> View {
    text(title)
        .grow()
        .min_w(0.)
        .truncate()
        .text_size(TITLE_SIZE)
        .reactive_style(move || {
            Styles::new().text_color(if active() {
                token("console.text")
            } else {
                token("console.text_tertiary")
            })
        })
}

pub fn draft_badge() -> View {
    row()
        .w(STATUS_SLOT)
        .h(STATUS_SLOT)
        .shrink_0()
        .items_center()
        .justify_center()
        .tooltip("Unsent draft")
        .text_color(token("console.text_tertiary"))
        .child(app_icon(IconName::Pencil, 12.))
}

pub fn scheduled_badge(has_automation: bool, has_webhook: bool) -> View {
    let (icon, tip) = match (has_automation, has_webhook) {
        (true, true) => (IconName::Calendar, "Active automation & webhook"),
        (true, false) => (IconName::Calendar, "Scheduled automation"),
        (false, true) => (IconName::Zap, "Active webhook subscription"),
        (false, false) => (IconName::Calendar, ""),
    };
    row()
        .w(STATUS_SLOT)
        .h(STATUS_SLOT)
        .shrink_0()
        .items_center()
        .justify_center()
        .tooltip(tip)
        .text_color(token("console.accent"))
        .child(app_icon(icon, 12.))
}
