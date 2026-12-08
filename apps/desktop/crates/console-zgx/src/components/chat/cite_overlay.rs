//! Floating Copy + Cite overlay for transcript text selection.

use std::rc::Rc;

use zgx::{compose::prelude::*, cursor::Cursor, theme::token};

use crate::icons::{IconName, app_icon};

use super::{BORDER, OVERLAY_STRONG, RAISED, TEXT_SECONDARY};

/// Floating Copy + Cite strip shown above an active transcript selection.
pub fn cite_popup(
    x: f32,
    y: f32,
    on_cite: Rc<dyn Fn()>,
    on_copy: Rc<dyn Fn()>,
) -> View {
    row()
        .id("cite-popup-strip")
        .absolute()
        .left(x.max(0.))
        .top(y.max(0.))
        .p(3.)
        .rounded(8.)
        .border(1.)
        .border_color(token(BORDER))
        .bg(token(RAISED))
        .items_center()
        .gap(2.)
        .child(popup_pill("cite-popup", IconName::Reply, "Reply  r", on_cite))
        .child(popup_pill("copy-popup", IconName::Copy, "Copy  c", on_copy))
}

fn popup_pill(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    on_click: Rc<dyn Fn()>,
) -> View {
    row()
        .id(id)
        .w(24.)
        .h(24.)
        .rounded(6.)
        .items_center()
        .justify_center()
        .cursor(Cursor::Pointer)
        .text_color(token(TEXT_SECONDARY))
        .hover(|s| s.bg(token(OVERLAY_STRONG)))
        .tooltip(tooltip)
        .child(app_icon(icon, 13.))
        .on_click(move || on_click())
}
