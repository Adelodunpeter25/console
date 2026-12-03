//! A chip that names a server and opens a menu of the saved ones. Used where a
//! surface has no chat of its own (Settings, a new chat), so the server is a
//! visible choice and never a hidden default.

use std::rc::Rc;

use gpui::{App, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px};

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

    dropdown_menu(
        trigger,
        id,
        &handle,
        MenuAlign::BelowLeft,
        move |_| {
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
        },
    )
    .into_any_element()
}
