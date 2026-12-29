use gpui::{
    App, ElementId, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use std::rc::Rc;

use crate::primitives::tooltip::Tooltip;
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

type ToggleFn = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// The card every collapsible sidebar header shares: a soft rounded
/// background that shows on hover, a leading chevron that is always visible (rotated when the
/// section is collapsed), and the label.
fn header_card(theme: Theme, id: SharedString) -> gpui::Stateful<gpui::Div> {
    div()
        .id(ElementId::Name(id))
        .w_full()
        .h(px(32.0))
        .mt(px(4.0))
        .px(px(8.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_between()
        .hover(|s| s.bg(theme.sidebar_item_background))
}

fn header_chevron(theme: Theme, collapsed: bool) -> impl IntoElement {
    app_icon(IconName::ChevronDown, 12.0, theme.text_ghost).when(collapsed, |icon| {
        icon.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.75)))
    })
}

fn header_label(theme: Theme, label: impl Into<SharedString>, count: usize) -> gpui::Div {
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(px(14.5))
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_secondary)
                .child(label.into()),
        )
        .child(
            div()
                .flex_none()
                .pb(px(2.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::NORMAL)
                .text_color(theme.text_ghost)
                .child(count.to_string()),
        )
}

/// Pinned, Drafts and Settled share this layout: a clickable,
/// keyboard-toggleable card.
fn section_header(
    theme: Theme,
    group_name: impl Into<SharedString>,
    toggle_id: ElementId,
    label: impl Into<SharedString>,
    count: usize,
    collapsed: bool,
    on_toggle: ToggleFn,
) -> impl IntoElement {
    let toggle_on_click = on_toggle.clone();
    let toggle_on_key = on_toggle;

    header_card(theme, group_name.into()).child(
        div()
            .id(toggle_id)
            .tab_index(0)
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(10.0))
            .cursor_default()
            .child(header_chevron(theme, collapsed))
            .child(header_label(theme, label, count))
            .on_click(move |_, window, cx| (toggle_on_click)(window, cx))
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    (toggle_on_key)(window, cx);
                    cx.stop_propagation();
                }
            }),
    )
}

/// "My workspaces" label above Pinned and the project cards. The whole row
/// toggles the section; its chevron shows on hover.
pub fn workspaces_label(theme: Theme, collapsed: bool, on_toggle: ToggleFn) -> impl IntoElement {
    let toggle_on_key = on_toggle.clone();
    div()
        .id("sidebar-workspaces-toggle")
        .group("sidebar-workspaces-header")
        .tab_index(0)
        .w_full()
        .h(px(28.0))
        .mt(px(6.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .justify_between()
        .cursor_default()
        .on_click(move |_, window, cx| (on_toggle)(window, cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                (toggle_on_key)(window, cx);
                cx.stop_propagation();
            }
        })
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_tertiary)
                .child("My workspaces"),
        )
        .child(
            app_icon(IconName::ChevronDown, 13.0, theme.text_tertiary)
                .when(collapsed, |icon| {
                    icon.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.75)))
                })
                .invisible()
                .group_hover("sidebar-workspaces-header", |icon| icon.visible()),
        )
}

/// A project card: chevron, the project name, and a plain `+` on the right
/// that starts a new chat in that project. Clicking the card collapses or
/// expands it.
pub fn project_header(
    theme: Theme,
    name: String,
    key: String,
    count: usize,
    collapsed: bool,
    on_new_chat: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_toggle: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
) -> impl IntoElement {
    let group_name: SharedString = format!("sidebar-project-header-{key}").into();
    let toggle_key = key.clone();
    let new_chat_key = key.clone();

    header_card(theme, group_name)
        .child(
            div()
                .id(ElementId::Name(
                    format!("sidebar-project-toggle-{key}").into(),
                ))
                .tab_index(0)
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_default()
                .on_click(move |_, window, cx| (on_toggle)(toggle_key.clone(), window, cx))
                .child(header_chevron(theme, collapsed))
                .child(header_label(theme, name, count)),
        )
        .child(
            div()
                .id(ElementId::Name(format!("btn-new-chat-{key}").into()))
                .size(px(20.0))
                .flex_none()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_default()
                .hover(|s| s.bg(theme.overlay))
                .active(|s| s.bg(theme.overlay_strong))
                .tooltip(Tooltip::text("New chat"))
                .on_click(move |_, window, cx| (on_new_chat)(new_chat_key.clone(), window, cx))
                .child(app_icon(IconName::Plus, 14.0, theme.text_secondary)),
        )
}

/// Collapsible header card for the Pinned sessions group.
pub fn pinned_group_header(
    theme: Theme,
    count: usize,
    collapsed: bool,
    on_toggle: ToggleFn,
) -> impl IntoElement {
    section_header(
        theme,
        "sidebar-group-header-pinned",
        ElementId::Name("sidebar-group-toggle-pinned".into()),
        "Pinned",
        count,
        collapsed,
        on_toggle,
    )
}

/// Collapsible header card for the Settled chats group, which always sits at
/// the bottom of the list.
pub fn settled_group_header(
    theme: Theme,
    count: usize,
    collapsed: bool,
    on_toggle: ToggleFn,
) -> impl IntoElement {
    // Settled chats read as archived (rows are dimmed to match), so their
    // header is dimmed too.
    div().opacity(0.7).child(section_header(
        theme,
        "sidebar-group-header-settled",
        ElementId::Name("sidebar-group-toggle-settled".into()),
        "Settled",
        count,
        collapsed,
        on_toggle,
    ))
}

pub fn snoozed_group_header(
    theme: Theme,
    count: usize,
    collapsed: bool,
    on_toggle: ToggleFn,
) -> impl IntoElement {
    section_header(
        theme,
        "sidebar-group-header-snoozed",
        ElementId::Name("sidebar-group-toggle-snoozed".into()),
        "Snoozed",
        count,
        collapsed,
        on_toggle,
    )
}

/// Section header for the search results list, using the same height and
/// typography as the other sidebar section headers.
pub fn search_results_group_header(
    theme: Theme,
    label: impl Into<SharedString>,
) -> impl IntoElement {
    div()
        .h(px(28.0))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .h(px(22.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .text_size(px(14.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(label.into()),
        )
}
