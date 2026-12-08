use console_core::ForwardedPort;
use zgx::{
    compose::{View, prelude::*},
    reactive::Signal,
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::Action1;

/// The forwarded-ports popover trigger and panel, mirroring the GPUI
/// `PortsPopover`: a port icon that highlights when anything is forwarded, and
/// a panel listing each port with open-in-browser and unforward buttons.
///
/// `open` is the caller-owned popover state; the panel closes itself before
/// running a row's action.
pub fn ports_popover(
    open: Signal<bool>,
    ports: &[ForwardedPort],
    on_open_url: Action1<String>,
    on_unforward: Action1<u16>,
) -> View {
    let has_ports = !ports.is_empty();

    let open_trigger = open.clone();
    let trigger = row()
        .id("titlebar-ports-trigger")
        .mt(4.)
        .w(26.)
        .h(26.)
        .rounded(6.)
        .items_center()
        .justify_center()
        .when(has_ports, |style| style.text_color(token("console.accent")))
        .when(!has_ports, |style| {
            style.text_color(token("console.text_tertiary"))
        })
        .hover(|style| style.bg(token("console.overlay")))
        .active(|style| style.bg(token("console.overlay_strong")))
        .tooltip("Forwarded ports")
        .child(app_icon(IconName::Port, 14.))
        .on_click(move || {
            open_trigger.set(true);
        });

    let ports: Vec<ForwardedPort> = ports.to_vec();
    let panel_ports = ports.clone();
    let panel_open = open.clone();

    popover("titlebar-ports-popover", open, trigger).child(
        column()
            .w(240.)
            .p(8.)
            .rounded(8.)
            .bg(token("console.surface"))
            .border(1.)
            .border_color(token("console.border"))
            .flex()
            .flex_col()
            .gap(6.)
            .child(
                text("Forwarded ports")
                    .px(6.)
                    .py(4.)
                    .text_size(12.)
                    .text_color(token("console.text_secondary")),
            )
            .child(if panel_ports.is_empty() {
                text("No active forwarded ports")
                    .px(6.)
                    .py(8.)
                    .text_size(11.5)
                    .text_color(token("console.text_ghost"))
            } else {
                column().gap(2.).children(panel_ports.iter().map(|port| {
                    // The callback takes u16 socket ports; the wire type is
                    // i32, cast at the boundary.
                    let port_num = port.port as u16;
                    let port_url = port.url.clone();
                    let on_open = on_open_url.clone();
                    let on_unforward = on_unforward.clone();
                    let close = panel_open.clone();
                    let close_open = close.clone();
                    let close_unforward = close.clone();

                    row()
                        .h(28.)
                        .px(6.)
                        .rounded(4.)
                        .items_center()
                        .justify_between()
                        .hover(|style| style.bg(token("console.overlay")))
                        .child(
                            row()
                                .items_center()
                                .gap(6.)
                                // Active green dot
                                .child(div().w(6.).h(6.).rounded(3.).bg(token("console.success")))
                                .child(
                                    text(port_num.to_string())
                                        .text_size(12.5)
                                        .text_color(token("console.text")),
                                ),
                        )
                        .child(
                            row()
                                .items_center()
                                .gap(2.)
                                // Globe icon button -> open in browser
                                .child(
                                    row()
                                        .id(format!("open-port-{port_num}"))
                                        .w(22.)
                                        .h(22.)
                                        .rounded(4.)
                                        .items_center()
                                        .justify_center()
                                        .text_color(token("console.text_secondary"))
                                        .hover(|style| style.bg(token("console.overlay_strong")))
                                        .child(app_icon(IconName::Globe, 12.))
                                        .on_click(move || {
                                            close_open.set(false);
                                            on_open(port_url.clone());
                                        }),
                                )
                                // X icon button -> unforward
                                .child(
                                    row()
                                        .id(format!("unforward-port-{port_num}"))
                                        .w(22.)
                                        .h(22.)
                                        .rounded(4.)
                                        .items_center()
                                        .justify_center()
                                        .text_color(token("console.text_tertiary"))
                                        .hover(|style| style.bg(token("console.badge")))
                                        .child(app_icon(IconName::X, 11.))
                                        .on_click(move || {
                                            close_unforward.set(false);
                                            on_unforward(port_num);
                                        }),
                                ),
                        )
                }))
            }),
    )
}
