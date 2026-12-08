//! Common UI components ported from the GPUI `console-ui::common` modules to
//! the zgx compose grammar. Module and component names follow the originals;
//! the grammar is adapted (tokens instead of a `Theme` struct, `Signal`s for
//! menu open state, `Rc<dyn Fn()>` for window callbacks). GPUI machinery with
//! no zgx counterpart is noted at each adaptation site.
//!
//! Nothing here is wired into the shell yet, so most items carry
//! `#[allow(dead_code)]`.

pub(crate) use std::collections::{HashMap, HashSet};
pub(crate) use std::rc::Rc;
pub(crate) use std::sync::Arc;

pub(crate) use console_core::{
    ContextSnapshot, GitBranchInfo, GithubRepo, ImageAttachment, ProjectInfo, QueuedPrompt,
    SlashCommandInfo, UsageLimit, UsageReport,
};
pub(crate) use zgx::{
    compose::{Context, View, prelude::*},
    cursor::Cursor,
    reactive::Signal,
    scene::Color,
    theme::{Themed, token},
};

pub(crate) use crate::icons::{IconName, app_icon};

pub type Action = Rc<dyn Fn() + 'static>;

/// Callback carrying one `String` argument (a path, id or branch name).
pub type StringAction = Rc<dyn Fn(String) + 'static>;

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

// The GPUI Theme exposes semantic colors (danger, warning, gauge, favorite,
// inset, inverse…) that the shared token set does not carry. The fixed hues
// below stand in for them until they graduate to tokens.
fn danger() -> Themed<Color> {
    rgb(0xE5484D).into()
}
fn warning() -> Themed<Color> {
    rgb(0xF5A623).into()
}
fn gauge() -> Themed<Color> {
    token("console.accent").into()
}
fn favorite() -> Themed<Color> {
    rgb(0xF5C518).into()
}
fn inverse() -> Themed<Color> {
    rgb(0xFFFFFF).into()
}
fn on_inverse() -> Themed<Color> {
    rgb(0x101010).into()
}
/// Plain `Color` variants for the places that tint with alpha.
fn danger_rgb() -> Color {
    rgb(0xE5484D)
}

/// A 1px horizontal rule, the stand-in for GPUI's `border_b_1` styling.
fn divider() -> View {
    div().w_full().h(1.).shrink_0().bg(token("console.border"))
}

/// The GPUI originals called `.opacity(a)` on colors to tint them; zgx colors
/// carry alpha in the fourth channel, so this rebuilds the color with one.
fn tint_rgb(color: Color, alpha: f32) -> Color {
    Color(
        color.0,
        color.1,
        color.2,
        (alpha.clamp(0., 1.) * 255.) as u8,
    )
}

fn tinted(color: impl Into<Themed<Color>>, alpha: f32) -> Themed<Color> {
    let _ = tint_rgb;
    let tint = |c: Color| Color(c.0, c.1, c.2, (alpha.clamp(0., 1.) * 255.) as u8);
    match color.into() {
        Themed::Value(c) => Themed::Value(tint(c)),
        // A token's value only resolves at render time, so a tinted token
        // falls back to the token itself (no alpha wash).
        themed @ Themed::Token(_) => themed,
    }
}

pub mod attachment;
pub mod autocomplete;
pub mod chat_loading_skeleton;
pub mod composer_pills;
pub mod composer_view;
pub mod copy_button;
pub mod error_banner;
pub mod file_browser;
pub mod file_mention_chip;
pub mod floating_composer;
pub mod github_menu;
pub mod global_search_panel;
pub mod image_hover;
pub mod image_viewer;
pub mod input;
pub mod mic_button;
pub mod model_picker;
pub mod notice_banner;
pub mod palette;
pub mod picker_menus;
pub mod pill_popovers;
pub mod project_browse_palette;
pub mod queued_prompt_card;
pub mod quick_open_palette;
pub mod server_selector;
pub mod stripe;
pub mod usage_meter;
pub mod usage_panel;
pub mod workspace_footer;

#[allow(unused_imports)]
pub use attachment::*;
#[allow(unused_imports)]
pub use autocomplete::*;
#[allow(unused_imports)]
pub use chat_loading_skeleton::*;
#[allow(unused_imports)]
pub use composer_pills::*;
#[allow(unused_imports)]
pub use composer_view::*;
#[allow(unused_imports)]
pub use copy_button::*;
#[allow(unused_imports)]
pub use error_banner::*;
#[allow(unused_imports)]
pub use file_browser::*;
#[allow(unused_imports)]
pub use file_mention_chip::*;
#[allow(unused_imports)]
pub use floating_composer::*;
#[allow(unused_imports)]
pub use github_menu::*;
#[allow(unused_imports)]
pub use global_search_panel::*;
#[allow(unused_imports)]
pub use image_hover::*;
#[allow(unused_imports)]
pub use image_viewer::*;
#[allow(unused_imports)]
pub use input::*;
#[allow(unused_imports)]
pub use mic_button::*;
#[allow(unused_imports)]
pub use model_picker::*;
#[allow(unused_imports)]
pub use notice_banner::*;
#[allow(unused_imports)]
pub use palette::*;
#[allow(unused_imports)]
pub use picker_menus::*;
#[allow(unused_imports)]
pub use pill_popovers::*;
#[allow(unused_imports)]
pub use project_browse_palette::*;
#[allow(unused_imports)]
pub use queued_prompt_card::*;
#[allow(unused_imports)]
pub use quick_open_palette::*;
#[allow(unused_imports)]
pub use server_selector::*;
#[allow(unused_imports)]
pub use stripe::*;
#[allow(unused_imports)]
pub use usage_meter::*;
#[allow(unused_imports)]
pub use usage_panel::*;
#[allow(unused_imports)]
pub use workspace_footer::*;
