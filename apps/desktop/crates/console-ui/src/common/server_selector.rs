//! A chip that names a server and opens a menu of the saved ones. Used where a
//! surface has no chat of its own (Settings, a new chat), so the server is a
//! visible choice and never a hidden default.

use std::rc::Rc;

use gpui::{
    App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::primitives::icons::{IconName, app_icon};
use crate::primitives::menu::{ContextMenuHandle, MenuAlign, MenuItem, dropdown_menu};
use crate::settings::{EnvironmentRow, ProbeState};
use crate::theme::Theme;

/// The chip. `selected` is the server id currently in use; `id` keeps two
/// selectors on one screen apart.
pub fn server_selector(
    id: &'static str,
    theme: &Theme,
    servers: Vec<EnvironmentRow>,
    selected: Option<String>,
    handle: ContextMenuHandle,
    on_select: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
) -> gpui::AnyElement {
    let label = selected
        .as_deref()
        .and_then(|id| servers.iter().find(|s| s.id == id))
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "Choose a server".to_string());
    let trigger = div()
        .id(id)
        .h(px(26.0))
        .px(px(8.0))
        .rounded(px(6.0))
        .bg(theme.overlay)
        .hover(|s| s.bg(theme.overlay_strong))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_x(px(5.0))
        .child(app_icon(IconName::Server, 11.0, theme.text_secondary))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(11.5))
                .text_color(theme.text_secondary)
                .child(label),
        )
        .child(app_icon(IconName::ChevronDown, 11.0, theme.text_tertiary));

    server_menu(trigger, id, servers, selected, handle, on_select)
}

/// The settings sidebar's form of the selector: the server's name over its
/// connection state.
pub fn server_header(
    id: &'static str,
    theme: &Theme,
    servers: Vec<EnvironmentRow>,
    selected: Option<String>,
    handle: ContextMenuHandle,
    on_select: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
) -> gpui::AnyElement {
    let server = selected
        .as_deref()
        .and_then(|id| servers.iter().find(|s| s.id == id));
    let label = server
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "Choose a server".to_string());
    let status = server.map(|s| match s.probe_state {
        ProbeState::Ok => "Online",
        ProbeState::Reconnecting => "Reconnecting…",
        ProbeState::NotPaired => "Not paired",
        ProbeState::Failed => "Unreachable",
        ProbeState::Unknown | ProbeState::Probing => "Checking…",
    });
    let hover = theme.overlay;
    let trigger = div()
        .id(id)
        .w_full()
        .h(px(48.0))
        .px(px(10.0))
        .rounded(px(7.0))
        .hover(move |s| s.bg(hover))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .flex_none()
                .size(px(28.0))
                .rounded(px(7.0))
                .bg(theme.overlay_strong)
                .flex()
                .items_center()
                .justify_center()
                .child(app_icon(IconName::Server, 14.0, theme.text)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text)
                        .child(label),
                )
                .children(status.map(|status| {
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.text_tertiary)
                        .child(status)
                })),
        )
        .child(app_icon(
            IconName::ChevronsUpDown,
            13.0,
            theme.text_tertiary,
        ));

    server_menu(trigger, id, servers, selected, handle, on_select)
}

fn server_menu(
    trigger: Stateful<Div>,
    id: &'static str,
    servers: Vec<EnvironmentRow>,
    selected: Option<String>,
    handle: ContextMenuHandle,
    on_select: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
) -> gpui::AnyElement {
    dropdown_menu(trigger, id, &handle, MenuAlign::BelowLeft, move |_| {
        servers
            .iter()
            .map(|server| {
                let server_id = server.id.clone();
                let on_select = on_select.clone();
                let label = if server.probe_state == ProbeState::Failed {
                    format!("{} (unreachable)", server.name)
                } else {
                    server.name.clone()
                };
                MenuItem::new(label, move |window, cx| {
                    (on_select)(server_id.clone(), window, cx);
                })
                .icon(IconName::Server.path())
                .selected(selected.as_deref() == Some(server.id.as_str()))
            })
            .collect()
    })
    .into_any_element()
}
