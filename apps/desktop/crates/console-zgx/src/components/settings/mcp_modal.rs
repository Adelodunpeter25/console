//! The add/edit MCP server form, as GPUI `mcp_modal.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/mcp_modal.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use console_core::types::mcp::{McpAuthType, McpTransportType};
use std::rc::Rc;
use zgx::{compose::View, reactive::Signal};

/// The add/edit MCP server form.
///
/// The fields each carry their own [`Signal<String>`]; values are read at
/// save time. The transport and auth choices are set on the owner, which
/// rebuilds the modal.
pub struct McpModal {
    pub modal_mode: McpModalMode,
    pub selected_transport: McpTransportType,
    pub selected_auth: McpAuthType,
    pub name_input: Signal<String>,
    pub url_input: Signal<String>,
    pub command_input: Signal<String>,
    pub args_input: Signal<String>,
    pub env_input: Signal<String>,
    /// The static-auth secret. Only shown for a remote server with static
    /// auth, and only ever empty: the stored token is never sent back.
    pub token_input: Signal<String>,
    pub action_error: Option<String>,
    pub is_submitting: bool,
    pub on_close_modal: Rc<dyn Fn()>,
    pub on_select_transport: Rc<dyn Fn(McpTransportType)>,
    pub on_select_auth: Rc<dyn Fn(McpAuthType)>,
    pub on_save: Rc<dyn Fn()>,
}

impl McpModal {
    pub fn modal(&self) -> Modal {
        let is_edit = matches!(self.modal_mode, McpModalMode::Edit(_));
        let on_close = self.on_close_modal.clone();
        let on_save = self.on_save.clone();
        let on_select_trans = self.on_select_transport.clone();
        let on_select_auth = self.on_select_auth.clone();

        let title = if is_edit {
            "Edit MCP Server"
        } else {
            "Add MCP Server"
        };

        // The fields scroll; the title and the buttons stay put, so a long
        // form on a short window still has a way out.
        let mut body = column()
            .gap(12.)
            .child(labeled_field("Server Name / ID", &self.name_input))
            .child(
                column()
                    .gap(4.)
                    .child(
                        text("Transport Type")
                            .text_size(12.)
                            .font_weight(500)
                            .text_color(t("console.text")),
                    )
                    .child(
                        row()
                            .gap(8.)
                            .child(self.choice_chip(
                                "Local (stdio)",
                                self.selected_transport == McpTransportType::Stdio,
                                {
                                    let on_select_trans = on_select_trans.clone();
                                    move || on_select_trans(McpTransportType::Stdio)
                                },
                            ))
                            .child(self.choice_chip(
                                "Remote (HTTP / SSE)",
                                self.selected_transport == McpTransportType::Http,
                                {
                                    let on_select_trans = on_select_trans.clone();
                                    move || on_select_trans(McpTransportType::Http)
                                },
                            )),
                    ),
            );

        if self.selected_transport == McpTransportType::Stdio {
            body = body
                .child(labeled_field("Command", &self.command_input))
                .child(labeled_field(
                    "Arguments (space-delimited)",
                    &self.args_input,
                ))
                .child(labeled_field(
                    "Environment Variables (KEY=VAL, comma-separated)",
                    &self.env_input,
                ));
        }

        if self.selected_transport == McpTransportType::Http {
            body = body
                .child(labeled_field("Endpoint URL", &self.url_input))
                .child(
                    column()
                        .gap(4.)
                        .child(
                            text("Authentication")
                                .text_size(12.)
                                .font_weight(500)
                                .text_color(t("console.text")),
                        )
                        .child(
                            row()
                                .gap(8.)
                                .child(self.choice_chip(
                                    "OAuth 2.1 (Browser)",
                                    self.selected_auth == McpAuthType::Oauth2,
                                    {
                                        let on_select_auth = on_select_auth.clone();
                                        move || on_select_auth(McpAuthType::Oauth2)
                                    },
                                ))
                                .child(self.choice_chip(
                                    "Static Token",
                                    self.selected_auth == McpAuthType::Static,
                                    {
                                        let on_select_auth = on_select_auth.clone();
                                        move || on_select_auth(McpAuthType::Static)
                                    },
                                ))
                                .child(self.choice_chip(
                                    "None",
                                    self.selected_auth == McpAuthType::None,
                                    {
                                        let on_select_auth = on_select_auth.clone();
                                        move || on_select_auth(McpAuthType::None)
                                    },
                                )),
                        ),
                );
        }

        // The static-auth secret. Only a remote server authenticates
        // with a token, and the field is always empty: the server
        // stores the token and never sends it back, so an empty field
        // leaves the stored one alone.
        if self.selected_transport == McpTransportType::Http
            && self.selected_auth == McpAuthType::Static
        {
            body = body.child(labeled_field("Token", &self.token_input));
        }

        if let Some(err) = &self.action_error {
            body = body.child(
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

        let mut save = accent_button(
            if self.is_submitting {
                "Saving..."
            } else {
                "Save Server"
            },
            {
                let f = on_save.clone();
                move || f()
            },
        )
        .px(12.)
        .py(5.);
        if self.is_submitting {
            save = save.opacity(0.5);
        }

        let footer = row()
            .items_center()
            .justify_end()
            .gap(8.)
            .mt(6.)
            .child(
                ghost_button("Cancel", {
                    let f = on_close.clone();
                    move || f()
                })
                .px(10.)
                .py(5.),
            )
            .child(save);

        Modal {
            title: title.to_string(),
            width: 520.0,
            content: body,
            footer,
            on_close,
        }
    }

    /// One selectable chip in the transport / auth rows.
    fn choice_chip(&self, label: &str, is_sel: bool, on_select: impl Fn() + 'static) -> View {
        button()
            .px(10.)
            .py(5.)
            .rounded(6.)
            .cursor(Cursor::Pointer)
            .bg(if is_sel {
                t("console.accent")
            } else {
                t("console.overlay")
            })
            .text_size(12.)
            .font_weight(500)
            .on_click(on_select)
            .child(text(label).text_color(if is_sel {
                on_inverse()
            } else {
                t("console.text")
            }))
    }
}
