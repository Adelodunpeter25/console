use zgx::{compose::prelude::*, theme::token};

use crate::icons::{IconName, app_icon};

/// Lets a builder accept `IconName`, `Option<IconName>`, or `()` for no icon.
pub trait IntoOptionalIcon {
    fn into_optional_icon(self) -> Option<IconName>;
}

impl IntoOptionalIcon for IconName {
    fn into_optional_icon(self) -> Option<IconName> {
        Some(self)
    }
}

impl IntoOptionalIcon for Option<IconName> {
    fn into_optional_icon(self) -> Option<IconName> {
        self
    }
}

impl IntoOptionalIcon for () {
    fn into_optional_icon(self) -> Option<IconName> {
        None
    }
}

pub fn toolbar_button(label: impl Into<String>, icon: impl IntoOptionalIcon) -> View {
    let label = label.into();
    let mut button = row()
        .h(26.)
        .px(8.)
        .gap(6.)
        .items_center()
        .text_size(12.)
        .text_color(token("console.text_secondary"))
        .hover(|style| {
            style
                .bg(token("console.overlay"))
                .text_color(token("console.text"))
        });
    if let Some(icon) = icon.into_optional_icon() {
        button = button.child(app_icon(icon, 13.));
    }
    if !label.is_empty() {
        button = button.child(text(label).min_w(0.).truncate());
    }
    button
}

pub fn panel(title: impl Into<String>, child: impl Into<View>) -> View {
    column()
        .w_full()
        .gap(10.)
        .p(12.)
        .rounded(8.)
        .bg(token("console.raised"))
        .border(1.)
        .border_color(token("console.border"))
        .child(
            text(title.into())
                .text_size(13.)
                .font_weight(600)
                .text_color(token("console.text")),
        )
        .child(child.into())
}

pub fn empty_state(
    icon: impl IntoOptionalIcon,
    title: impl Into<String>,
    body: impl Into<String>,
) -> View {
    let mut state = column()
        .w_full()
        .grow()
        .items_center()
        .justify_center()
        .gap(8.)
        .p(16.);
    if let Some(icon) = icon.into_optional_icon() {
        state = state.child(app_icon(icon, 24.));
    }
    state
        .child(
            text(title.into())
                .text_size(13.)
                .font_weight(600)
                .text_color(token("console.text_secondary")),
        )
        .child(
            text(body.into())
                .text_size(12.)
                .line_height(18.)
                .text_wrap(true)
                .text_color(token("console.text_tertiary")),
        )
}

pub fn chip(value: impl Into<String>) -> View {
    row()
        .h(22.)
        .px(8.)
        .shrink_0()
        .items_center()
        .rounded(6.)
        .bg(token("console.overlay"))
        .border(1.)
        .border_color(token("console.border"))
        .child(
            text(value.into())
                .text_size(12.)
                .text_color(token("console.text_secondary")),
        )
}

pub fn section_label(value: impl Into<String>) -> View {
    text(value.into())
        .mb(4.)
        .text_size(12.)
        .font_weight(600)
        .text_color(token("console.text_tertiary"))
}

pub fn divider() -> View {
    div().h(1.).w_full().shrink_0().bg(token("console.border"))
}

pub fn loading_row(label: impl Into<String>) -> View {
    row()
        .h(26.)
        .w_full()
        .items_center()
        .gap(7.)
        .px(8.)
        .child(
            row()
                .text_color(token("console.accent"))
                .child(app_icon(IconName::LoaderCircle, 13.)),
        )
        .child(
            text(label.into())
                .text_size(12.)
                .text_color(token("console.text_tertiary")),
        )
}
