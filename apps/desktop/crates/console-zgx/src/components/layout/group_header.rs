use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::{Action, Action1};

/// The card every collapsible sidebar header shares: a soft rounded background
/// that shows on hover, a leading chevron that is always visible (rotated when
/// the section is collapsed), and the label.
fn header_card(id: &str) -> View {
    row()
        .id(id.to_owned())
        .w_full()
        .h(32.)
        .mt(4.)
        .px(8.)
        .rounded(8.)
        .items_center()
        .justify_between()
        .hover(|style| style.bg(token("console.sidebar_item")))
}

fn header_chevron(collapsed: bool) -> View {
    app_icon(IconName::ChevronDown, 12.)
        .when(collapsed, |icon| icon.rotate(std::f32::consts::PI * 1.5))
}

fn header_label(label: impl Into<String>, count: usize) -> View {
    row()
        .min_w(0.)
        .items_center()
        .gap(8.)
        .text_size(14.5)
        .child(
            text(label.into())
                .truncate()
                .font_weight(600)
                .text_color(token("console.text_secondary")),
        )
        .child(
            text(count.to_string())
                .shrink_0()
                .pb(2.)
                .text_size(12.)
                .text_color(token("console.text_ghost")),
        )
}

/// Pinned, Drafts and Settled share this layout: a clickable card.
fn section_header(
    group_name: &str,
    toggle_id: &str,
    label: impl Into<String>,
    count: usize,
    collapsed: bool,
    on_toggle: Action,
) -> View {
    header_card(group_name).child(
        row()
            .id(toggle_id.to_owned())
            .grow()
            .min_w(0.)
            .h_full()
            .items_center()
            .gap(10.)
            .child(header_chevron(collapsed))
            .child(header_label(label, count))
            .on_click(move || on_toggle()),
    )
}

/// "My workspaces" label above Pinned and the project cards. The whole row
/// toggles the section; its chevron is the hover affordance the GPUI port
/// reveals with group-hover, which zgx styles cannot express — it stays drawn.
pub fn workspaces_label(collapsed: bool, on_toggle: Action) -> View {
    row()
        .id("sidebar-workspaces-toggle")
        .w_full()
        .h(28.)
        .mt(6.)
        .px(8.)
        .items_center()
        .justify_between()
        .text_color(token("console.text_tertiary"))
        .child(
            text("My workspaces")
                .text_size(12.5)
                .font_weight(600)
                .text_color(token("console.text_tertiary")),
        )
        .child(header_chevron(collapsed))
        .on_click(move || on_toggle())
}

/// A project card: chevron, the project name, and a plain `+` on the right
/// that starts a new chat in that project. Clicking the card collapses or
/// expands it.
pub fn project_header(
    name: String,
    key: String,
    count: usize,
    collapsed: bool,
    on_new_chat: Action1<String>,
    on_toggle: Action1<String>,
) -> View {
    let toggle_key = key.clone();
    let new_chat_key = key.clone();

    header_card(&format!("sidebar-project-header-{key}"))
        .child(
            row()
                .id(format!("sidebar-project-toggle-{key}"))
                .grow()
                .min_w(0.)
                .h_full()
                .items_center()
                .gap(10.)
                .on_click(move || on_toggle(toggle_key.clone()))
                .child(header_chevron(collapsed))
                .child(header_label(name, count)),
        )
        .child(
            row()
                .id(format!("btn-new-chat-{key}"))
                .w(20.)
                .h(20.)
                .shrink_0()
                .rounded(6.)
                .items_center()
                .justify_center()
                .text_color(token("console.text_secondary"))
                .hover(|style| style.bg(token("console.overlay")))
                .active(|style| style.bg(token("console.overlay_strong")))
                .tooltip("New chat")
                .child(app_icon(IconName::Plus, 14.))
                .on_click(move || on_new_chat(new_chat_key.clone())),
        )
}

/// Collapsible header card for the Pinned sessions group.
pub fn pinned_group_header(count: usize, collapsed: bool, on_toggle: Action) -> View {
    section_header(
        "sidebar-group-header-pinned",
        "sidebar-group-toggle-pinned",
        "Pinned",
        count,
        collapsed,
        on_toggle,
    )
}

/// Collapsible header card for the Settled chats group, which always sits at
/// the bottom of the list.
pub fn settled_group_header(count: usize, collapsed: bool, on_toggle: Action) -> View {
    section_header(
        "sidebar-group-header-settled",
        "sidebar-group-toggle-settled",
        "Settled",
        count,
        collapsed,
        on_toggle,
    )
}

/// Section header for the search results list, using the same height and
/// typography as the other sidebar section headers.
pub fn search_results_group_header(label: impl Into<String>) -> View {
    row().h(28.).items_center().justify_between().child(
        row()
            .h(22.)
            .items_center()
            .gap(4.)
            .text_size(14.5)
            .child(text(label.into()).text_color(token("console.text"))),
    )
}
