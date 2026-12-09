//! Forwarded ports popover matching the Conductor top-right title bar design.

use std::rc::Rc;

use console_core::ForwardedPort;
use gpui::{
    App, IntoElement, ParentElement, RenderOnce, StatefulInteractiveElement, Styled, Window, div,
    prelude::*, px, uniform_list,
};

use crate::primitives::menu::{MenuAlign, popover};
use crate::primitives::tooltip::Tooltip;
use crate::primitives::{ContextMenuHandle, IconName, app_icon};
use crate::theme::Theme;

#[derive(IntoElement)]
pub struct PortsPopover {
    ports: Rc<[ForwardedPort]>,
    menu_handle: ContextMenuHandle,
    on_open_url: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_unforward: Rc<dyn Fn(u16, &mut Window, &mut App) + 'static>,
}

impl PortsPopover {
    pub fn new(
        ports: Rc<[ForwardedPort]>,
        menu_handle: ContextMenuHandle,
        on_open_url: impl Fn(String, &mut Window, &mut App) + 'static,
        on_unforward: impl Fn(u16, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            ports,
            menu_handle,
            on_open_url: Rc::new(on_open_url),
            on_unforward: Rc::new(on_unforward),
        }
    }
}

impl RenderOnce for PortsPopover {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let ports = self.ports.clone();
        let has_ports = !ports.is_empty();
        let on_open = self.on_open_url.clone();
        let on_unforward = self.on_unforward.clone();

        let trigger_icon_color = if has_ports {
            theme.accent
        } else {
            theme.text_tertiary
        };

        let trigger = div()
            .id("titlebar-ports-trigger")
            .mt(px(4.0))
            .size(px(26.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme.overlay))
            .active(|s| s.bg(theme.overlay_strong))
            .tooltip(Tooltip::text("Forwarded ports"))
            .child(app_icon(IconName::Port, 14.0, trigger_icon_color));

        popover(
            trigger,
            &self.menu_handle,
            MenuAlign::BelowLeft,
            move |handle, _window, cx| {
                let theme = Theme::current(cx);
                let count = ports.len();

                let body = if ports.is_empty() {
                    div()
                        .px(px(6.0))
                        .py(px(8.0))
                        .text_size(px(11.5))
                        .text_color(theme.text_ghost)
                        .child("No active forwarded ports")
                        .into_any_element()
                } else {
                    // Virtualized: only the visible rows are built, and the list
                    // keeps its own scroll state, so scrolling and hovering a row
                    // never rebuild the rest.
                    let handle = handle.clone();
                    let rows = ports.clone();
                    let (on_open, on_unforward) = (on_open.clone(), on_unforward.clone());
                    div()
                        .h(px(count.min(MAX_VISIBLE_ROWS) as f32 * ROW_SLOT))
                        .on_scroll(|_, _, cx| cx.stop_propagation())
                        .child(
                            uniform_list("ports-popover-list", count, move |range, _, cx| {
                                let theme = Theme::current(cx);
                                range
                                    .map(|ix| {
                                        port_row(
                                            &rows[ix],
                                            &theme,
                                            &handle,
                                            &on_open,
                                            &on_unforward,
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .size_full(),
                        )
                        .into_any_element()
                };

                div()
                    .w(px(240.0))
                    .p(px(8.0))
                    .rounded(px(8.0))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_md()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(4.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(12.0))
                            .text_color(theme.text_secondary)
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Forwarded ports"),
                            )
                            .when(count > 0, |header| {
                                header.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_tertiary)
                                        .child(count.to_string()),
                                )
                            }),
                    )
                    .child(body)
                    .into_any_element()
            },
        )
    }
}

/// Each row sits in a fixed slot (28px row + 2px gap) so the list can virtualize.
const ROW_SLOT: f32 = 30.0;
const MAX_VISIBLE_ROWS: usize = 6;

fn port_row(
    port: &ForwardedPort,
    theme: &Theme,
    handle: &ContextMenuHandle,
    on_open: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_unforward: &Rc<dyn Fn(u16, &mut Window, &mut App) + 'static>,
) -> gpui::AnyElement {
    // The popover callback takes u16 socket ports; the wire type is i32.
    let port_num = port.port as u16;
    let url = port.url.clone();

    let open = icon_button(
        format!("open-port-{port_num}"),
        "Open in browser",
        IconName::Globe,
        12.0,
        theme.text_secondary,
        theme.overlay_strong,
        {
            let (on_open, handle) = (on_open.clone(), handle.clone());
            move |window, cx| {
                handle.close(window, cx);
                on_open(url.clone(), window, cx);
            }
        },
    );
    let unforward = icon_button(
        format!("unforward-port-{port_num}"),
        "Stop forwarding",
        IconName::X,
        11.0,
        theme.text_tertiary,
        theme.danger_soft,
        {
            let (on_unforward, handle) = (on_unforward.clone(), handle.clone());
            move |window, cx| {
                handle.close(window, cx);
                on_unforward(port_num, window, cx);
            }
        },
    );

    div()
        .h(px(ROW_SLOT))
        .w_full()
        .pb(px(2.0))
        .child(
            div()
                .size_full()
                .px(px(6.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .justify_between()
                .hover(|s| s.bg(theme.overlay))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().size(px(6.0)).rounded_full().bg(theme.success))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme.text)
                                .child(port_num.to_string()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .child(open)
                        .child(unforward),
                ),
        )
        .into_any_element()
}

fn icon_button(
    id: String,
    tooltip: &'static str,
    icon: IconName,
    size: f32,
    color: gpui::Hsla,
    hover_bg: gpui::Hsla,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(22.0))
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .tooltip(Tooltip::text(tooltip))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(app_icon(icon, size, color))
}
