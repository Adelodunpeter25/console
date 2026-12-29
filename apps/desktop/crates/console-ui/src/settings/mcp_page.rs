use super::kit::{
    button, card, empty, error_note, icon_button_labelled, led, note, page, quiet_button,
    remove_button, row, section, tag,
};
use crate::markdown::render::MONO_FAMILY;
use crate::primitives::icons::{IconName, app_icon};
use crate::primitives::motion;
use crate::theme::Theme;
use console_core::types::mcp::{
    McpConnectionStatus, McpServerConfig, McpToolInfo, McpTransportType,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpModalMode {
    Add,
    Edit(String),
}

#[derive(IntoElement)]
pub struct McpPage {
    pub servers: Vec<McpServerConfig>,
    pub loading: bool,
    pub expanded_server_id: Option<String>,
    /// The expanded server's tools; `None` while they load.
    pub expanded_tools: Option<Vec<McpToolInfo>>,
    pub action_error: Option<String>,

    // Callbacks
    pub on_open_add: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_open_edit: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    pub on_delete: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    pub on_connect: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    pub on_disconnect: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    pub on_toggle_expand: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
}

impl RenderOnce for McpPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let on_open_add = self.on_open_add.clone();

        let add = icon_button_labelled(
            &theme,
            "btn-add-mcp-server",
            IconName::Plus,
            "Add server",
            true,
            move |window, cx| (on_open_add)(window, cx),
        );

        page(
            &theme,
            "MCP Servers",
            "Connect tools through local commands or remote HTTP servers.",
            Some(add.into_any_element()),
        )
        .when_some(self.action_error.clone(), |el, err| {
            el.child(error_note(&theme, err).min_w_0())
        })
        .child(if self.loading && self.servers.is_empty() {
            card(&theme)
                .items_center()
                .gap(px(8.0))
                .py(px(48.0))
                .child(motion::spin(IconName::LoadingDot, 14.0, theme.accent))
                .child(note(&theme, "Loading MCP servers…"))
                .into_any_element()
        } else if self.servers.is_empty() {
            empty(
                &theme,
                IconName::Server,
                "No MCP servers yet. Add a local command or a remote HTTP server.",
            )
            .into_any_element()
        } else {
            section(
                &theme,
                "Servers",
                None::<gpui::Div>,
                self.render_server_list(cx),
            )
            .into_any_element()
        })
    }
}

impl McpPage {
    fn render_server_list(&self, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let expanded_id = self.expanded_server_id.clone();

        card(&theme).children(self.servers.iter().enumerate().map(|(index, server)| {
            let id = server.id.clone();
            let is_expanded = expanded_id.as_deref() == Some(&id);
            let on_edit = self.on_open_edit.clone();
            let on_delete = self.on_delete.clone();
            let on_connect = self.on_connect.clone();
            let on_disconnect = self.on_disconnect.clone();
            let on_expand = self.on_toggle_expand.clone();

            let connected = server.status == McpConnectionStatus::Connected;
            let needs_auth = server.status == McpConnectionStatus::NeedsAuth;
            let (status, color) = match &server.status {
                McpConnectionStatus::Connected => (
                    format!("Connected · {} tools", server.tool_count),
                    theme.success,
                ),
                McpConnectionStatus::Connecting => ("Connecting…".to_string(), theme.warning),
                McpConnectionStatus::NeedsAuth => ("Needs sign-in".to_string(), theme.warning),
                McpConnectionStatus::Disconnected => {
                    ("Disconnected".to_string(), theme.text_tertiary)
                }
                McpConnectionStatus::Error(e) => (format!("Error: {e}"), theme.danger),
            };
            let (transport, target) = match server.transport {
                McpTransportType::Stdio => {
                    let mut target = server.command.clone().unwrap_or_default();
                    if !server.args.is_empty() {
                        target = format!("{target} {}", server.args.join(" "));
                    }
                    ("stdio", target)
                }
                McpTransportType::Http => ("http", server.url.clone().unwrap_or_default()),
            };

            let connect_id = id.clone();
            let disconnect_id = id.clone();
            let edit_id = id.clone();
            let delete_id = id.clone();
            let expand_id = id.clone();

            let header = row(&theme, 0)
                .child(led(color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(server.name.clone()),
                                )
                                .child(tag(&theme, transport, theme.text_secondary)),
                        )
                        .child(note(&theme, target).font_family(MONO_FAMILY).truncate())
                        .child(note(&theme, status).text_color(color).truncate()),
                )
                .when(!connected, |el| {
                    el.child(button(
                        &theme,
                        ElementId::from(format!("mcp-connect-{id}")),
                        if needs_auth { "Authorize" } else { "Connect" },
                        needs_auth,
                        move |window, cx| (on_connect)(connect_id.clone(), window, cx),
                    ))
                })
                .when(connected, |el| {
                    el.child(quiet_button(
                        &theme,
                        ElementId::from(format!("mcp-disconnect-{id}")),
                        "Disconnect",
                        move |window, cx| (on_disconnect)(disconnect_id.clone(), window, cx),
                    ))
                })
                .child(quiet_button(
                    &theme,
                    ElementId::from(format!("mcp-edit-{id}")),
                    "Edit",
                    move |window, cx| (on_edit)(edit_id.clone(), window, cx),
                ))
                .child(remove_button(
                    &theme,
                    ElementId::from(format!("mcp-delete-{id}")),
                    "Delete",
                    move |window, cx| (on_delete)(delete_id.clone(), window, cx),
                ));

            div()
                .flex()
                .flex_col()
                .min_w_0()
                .when(index > 0, |el| el.border_t_1().border_color(theme.border))
                .child(header)
                .when(server.tool_count > 0, |el| {
                    el.child(
                        row(&theme, 1)
                            .id(ElementId::from(format!("mcp-tools-{id}")))
                            .min_h(px(38.0))
                            .gap(px(6.0))
                            .pl(px(38.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.overlay))
                            .on_click(move |_, window, cx| {
                                (on_expand)(expand_id.clone(), window, cx)
                            })
                            .child(app_icon(
                                if is_expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                },
                                12.0,
                                theme.text_secondary,
                            ))
                            .child(note(&theme, format!("{} tools", server.tool_count))),
                    )
                })
                .when(is_expanded && self.expanded_tools.is_none(), |el| {
                    el.child(
                        row(&theme, 1)
                            .min_h(px(44.0))
                            .pl(px(46.0))
                            .child(note(&theme, "Loading tools…")),
                    )
                })
                .when(is_expanded, |el| {
                    el.children(self.expanded_tools.iter().flatten().map(|tool| {
                        row(&theme, 1).min_h(px(44.0)).pl(px(46.0)).child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(tool.name.clone()),
                                )
                                .when_some(tool.description.clone(), |el, description| {
                                    el.child(note(&theme, description).truncate())
                                }),
                        )
                    }))
                })
        }))
    }
}
