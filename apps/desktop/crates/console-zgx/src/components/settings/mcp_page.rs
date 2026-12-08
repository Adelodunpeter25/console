//! The MCP servers page, as GPUI `mcp_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/mcp_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use crate::icons::{IconName, app_icon};
use console_core::types::mcp::{McpConnectionStatus, McpServerConfig, McpTransportType};
use std::rc::Rc;
use zgx::compose::View;

/// Is the MCP modal open to add a server or edit an existing one?
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpModalMode {
    Add,
    Edit(String),
}

pub struct McpPage {
    pub servers: Vec<McpServerConfig>,
    pub expanded_server_id: Option<String>,
    pub action_error: Option<String>,
    pub on_open_add: Rc<dyn Fn()>,
    pub on_open_edit: Rc<dyn Fn(String)>,
    pub on_delete: Rc<dyn Fn(String)>,
    pub on_connect: Rc<dyn Fn(String)>,
    pub on_disconnect: Rc<dyn Fn(String)>,
    pub on_toggle_expand: Rc<dyn Fn(String)>,
}

impl McpPage {
    pub fn view(&self) -> View {
        let mut page = column()
            .gap(16.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .gap(12.)
                    .child(
                        column()
                            .grow()
                            .min_w(0.)
                            .gap(4.)
                            .child(
                                text("Model Context Protocol (MCP)")
                                    .text_size(16.)
                                    .font_weight(600)
                                    .text_color(t("console.text")),
                            )
                            .child(
                                text(
                                    "Connect external tools and services via local stdio or remote HTTP servers.",
                                )
                                .text_size(12.5)
                                .text_color(t("console.text_secondary")),
                            ),
                    )
                    .child(
                        accent_button("Add Server", { let f = self.on_open_add.clone(); move || f() }).child(
                            row().text_color(on_inverse()).child(app_icon(IconName::Plus, 13.)),
                        ),
                    ),
            );
        if let Some(err) = &self.action_error {
            page = page.child(
                div()
                    .px(12.)
                    .py(8.)
                    .rounded(6.)
                    .bg(wash(danger_value(), 0.12))
                    .border(1.)
                    .border_color(danger())
                    .min_w(0.)
                    .child(text(err.clone()).text_size(12.).text_color(danger())),
            );
        }
        page.child(if self.servers.is_empty() {
            self.empty_state()
        } else {
            self.server_list()
        })
    }

    fn empty_state(&self) -> View {
        column()
            .items_center()
            .justify_center()
            .py(48.)
            .gap(12.)
            .border(1.)
            .border_color(t("console.border"))
            .rounded(8.)
            .bg(t("console.surface"))
            .child(
                row()
                    .text_color(t("console.text_ghost"))
                    .child(app_icon(IconName::Server, 36.)),
            )
            .child(
                text("No MCP servers configured")
                    .text_size(14.)
                    .font_weight(500)
                    .text_color(t("console.text")),
            )
            .child(
                text(
                    "Add local stdio commands or remote HTTP servers like Atlassian to equip the harness with dynamic tools.",
                )
                .max_w(380.)
                .text_align(TextAlign::Center)
                .text_size(12.)
                .text_color(t("console.text_secondary")),
            )
            .child(
                button()
                    .mt(4.)
                    .px(12.)
                    .py(6.)
                    .rounded(6.)
                    .bg(t("console.accent"))
                    .text_size(12.)
                    .font_weight(500)
                    .cursor(Cursor::Pointer)
                    .hover(|s| s.opacity(0.9))
                    .on_click({ let f = self.on_open_add.clone(); move || f() })
                    .child(
                        text("Add your first MCP server").text_color(on_inverse()),
                    ),
            )
    }

    fn server_list(&self) -> View {
        column()
            .min_w(0.)
            .gap(10.)
            .children(self.servers.iter().map(|server| self.server_card(server)))
    }

    fn server_card(&self, server: &McpServerConfig) -> View {
        let id = server.id.clone();
        let is_expanded = self.expanded_server_id.as_deref() == Some(&id);

        let (status_badge, status_color) = match &server.status {
            McpConnectionStatus::Connected => (
                format!("Connected ({} tools)", server.tools.len()),
                t("console.accent"),
            ),
            McpConnectionStatus::Connecting => ("Connecting...".to_string(), t("console.accent")),
            McpConnectionStatus::NeedsAuth => ("Needs Auth".to_string(), warning()),
            McpConnectionStatus::Disconnected => {
                ("Disconnected".to_string(), t("console.text_secondary"))
            }
            McpConnectionStatus::Error(e) => (format!("Error: {e}"), danger()),
        };

        let transport_badge = match server.transport {
            McpTransportType::Stdio => "stdio",
            McpTransportType::Http => "http",
        };

        let target_info = match server.transport {
            McpTransportType::Stdio => {
                let cmd = server.command.clone().unwrap_or_default();
                let args = server.args.join(" ");
                if args.is_empty() {
                    cmd
                } else {
                    format!("{cmd} {args}")
                }
            }
            McpTransportType::Http => server.url.clone().unwrap_or_default(),
        };

        let connect_label = match server.status {
            McpConnectionStatus::NeedsAuth => "Authorize",
            McpConnectionStatus::Connected => "Reconnect",
            _ => "Connect",
        };

        let mut card = column()
            .p(14.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .min_w(0.)
            .gap(8.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .gap(12.)
                    .child(
                        row()
                            .items_center()
                            .grow()
                            .min_w(0.)
                            .gap(8.)
                            .child(
                                text(server.name.clone())
                                    .min_w(0.)
                                    .truncate()
                                    .text_size(14.)
                                    .font_weight(600)
                                    .text_color(t("console.text")),
                            )
                            .child(
                                div()
                                    .shrink_0()
                                    .px(6.)
                                    .py(1.5)
                                    .rounded(4.)
                                    .bg(t("console.overlay"))
                                    .child(
                                        text(transport_badge)
                                            .text_size(10.5)
                                            .font_weight(500)
                                            .text_color(t("console.text_secondary")),
                                    ),
                            )
                            .child(
                                div()
                                    .px(6.)
                                    .py(1.5)
                                    .rounded(4.)
                                    .min_w(0.)
                                    .truncate()
                                    .bg(t("console.overlay"))
                                    .child(
                                        text(status_badge)
                                            .text_size(10.5)
                                            .font_weight(500)
                                            .text_color(status_color),
                                    ),
                            ),
                    )
                    .child(
                        row()
                            .shrink_0()
                            .items_center()
                            .gap(6.)
                            .child(
                                ghost_button(connect_label, {
                                    let on_connect = self.on_connect.clone();
                                    let id = id.clone();
                                    move || on_connect(id.clone())
                                })
                                .px(8.)
                                .py(4.),
                            )
                            .children((server.status == McpConnectionStatus::Connected).then(
                                || {
                                    ghost_button("Disconnect", {
                                        let on_disconnect = self.on_disconnect.clone();
                                        let id = id.clone();
                                        move || on_disconnect(id.clone())
                                    })
                                    .px(8.)
                                    .py(4.)
                                },
                            ))
                            .child(
                                ghost_button("Edit", {
                                    let on_open_edit = self.on_open_edit.clone();
                                    let id = id.clone();
                                    move || on_open_edit(id.clone())
                                })
                                .px(8.)
                                .py(4.),
                            )
                            .child(
                                button()
                                    .px(8.)
                                    .py(4.)
                                    .rounded(4.)
                                    .bg(wash(danger_value(), 0.12))
                                    .cursor(Cursor::Pointer)
                                    .hover(|s| s.bg(wash(danger_value(), 0.2)))
                                    .on_click({
                                        let on_delete = self.on_delete.clone();
                                        let id = id.clone();
                                        move || on_delete(id.clone())
                                    })
                                    .child(text("Delete").text_size(11.5).text_color(danger())),
                            ),
                    ),
            )
            .child(
                text(target_info)
                    .min_w(0.)
                    .truncate()
                    .text_size(12.)
                    .text_color(t("console.text_secondary")),
            );

        if !server.tools.is_empty() {
            let mut tools = column().gap(6.).child(
                button()
                    .items_center()
                    .gap(4.)
                    .cursor(Cursor::Pointer)
                    .on_click({
                        let on_toggle_expand = self.on_toggle_expand.clone();
                        let id = id.clone();
                        move || on_toggle_expand(id.clone())
                    })
                    .child(
                        row()
                            .text_color(t("console.text_secondary"))
                            .child(app_icon(
                                if is_expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                },
                                12.,
                            )),
                    )
                    .child(
                        text(format!("{} Advertised Tools", server.tools.len()))
                            .text_size(11.5)
                            .font_weight(500)
                            .text_color(t("console.text_secondary")),
                    ),
            );
            if is_expanded {
                tools = tools.child(
                    column()
                        .min_w(0.)
                        .gap(4.)
                        .p(8.)
                        .rounded(6.)
                        .bg(t("console.canvas"))
                        .children(server.tools.iter().map(|tool| {
                            column()
                                .min_w(0.)
                                .gap(2.)
                                .child(
                                    text(tool.name.clone())
                                        .min_w(0.)
                                        .truncate()
                                        .text_size(11.5)
                                        .font_weight(500)
                                        .text_color(t("console.text")),
                                )
                                .children(tool.description.clone().map(|desc| {
                                    text(desc)
                                        .min_w(0.)
                                        .truncate()
                                        .text_size(11.)
                                        .text_color(t("console.text_secondary"))
                                }))
                        })),
                );
            }
            card = card.child(tools);
        }

        card
    }
}
