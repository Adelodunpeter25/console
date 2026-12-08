//! Placeholder extra-keys bar, ported from `console-ui/src/terminal/extra_keys.rs`.

use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

/// Placeholder extra-keys bar, ported from `extra_keys.rs`: desktop has a
/// physical keyboard, so this stays a stub kept for parity experiments and is
/// not shown in the app.
#[must_use]
pub fn extra_keys_bar() -> View {
    row()
        .w_full()
        .items_center()
        .gap(6.)
        .px(8.)
        .py(6.)
        .bg(token("console.canvas"))
        .border(1.)
        .border_color(token("console.border"))
        .text_size(11.)
        .text_color(token("console.text_ghost"))
        .child("Extra keys (desktop stub)")
}
