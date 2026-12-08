//! The server and pair-a-phone dialogs, as GPUI `server_modal.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/server_modal.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use console_core::services::{PairingGrantData, ServerDevice};
use std::rc::Rc;
use zgx::{reactive::Signal, theme::Themed};

/// The add/edit server modal.
pub struct ServerModal {
    /// True when an existing server is being edited.
    pub is_edit: bool,
    pub name_input: Signal<String>,
    pub host_input: Signal<String>,
    /// The pairing code, redeemed for this device's own credential.
    pub code_input: Signal<String>,
    pub probe_state: ProbeState,
    /// The server's failure text, shown verbatim.
    pub error: Option<String>,
    pub on_close: Rc<dyn Fn()>,
    pub on_probe: Rc<dyn Fn()>,
    pub on_save: Rc<dyn Fn()>,
}

impl ServerModal {
    pub fn modal(&self) -> Modal {
        let (probe_text, probe_color) = match self.probe_state {
            ProbeState::Ok => ("Connected successfully", t("console.accent")),
            ProbeState::Reconnecting => ("Reconnecting...", warning()),
            ProbeState::Failed => ("Could not reach server", danger()),
            ProbeState::Probing => ("Testing connection...", t("console.accent")),
            ProbeState::Unknown => ("Click Test to verify connection", t("console.text_ghost")),
        };

        // The fields scroll inside the card: on a short window the
        // buttons below have to stay reachable.
        let mut body = column().gap(12.);
        // The name is only editable for a server that already exists:
        // a new one is named after the server it pairs with.
        if self.is_edit {
            body = body.child(labeled_field("Environment Name", &self.name_input));
        }
        body = body
            .child(labeled_field(
                "Host (e.g. 192.168.1.50:3000)",
                &self.host_input,
            ))
            .child(labeled_field(
                "Pairing code (from 'console pair' on the server)",
                &self.code_input,
            ));
        if let Some(error) = &self.error {
            body = body.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(danger()),
            );
        }

        // The action row: probe status on the left, Cancel/Test/Save on the
        // right. The shell draws the title bar and backdrop; only the body
        // and footer are this modal's own.
        let footer = row()
            .items_center()
            .justify_between()
            .child(
                row()
                    .gap(6.)
                    .items_center()
                    .child(status_dot(probe_color))
                    .child(text(probe_text).text_size(11.5).text_color(probe_color)),
            )
            .child(
                row()
                    .gap(8.)
                    .items_center()
                    .child(
                        button()
                            .px(8.)
                            .py(4.)
                            .rounded(5.)
                            .border(1.)
                            .border_color(border_strong())
                            .bg(t("console.raised"))
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay")))
                            .on_click({
                                let f = self.on_probe.clone();
                                move || f()
                            })
                            .child(
                                text("Test connection")
                                    .text_size(11.5)
                                    .text_color(t("console.text")),
                            ),
                    )
                    .child(
                        button()
                            .px(8.)
                            .py(4.)
                            .rounded(5.)
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay")))
                            .on_click({
                                let f = self.on_close.clone();
                                move || f()
                            })
                            .child(
                                text("Cancel")
                                    .text_size(11.5)
                                    .text_color(t("console.text_secondary")),
                            ),
                    )
                    .child(
                        button()
                            .px(10.)
                            .py(4.)
                            .rounded(5.)
                            .bg(t("console.accent"))
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.opacity(0.9))
                            .on_click({
                                let f = self.on_save.clone();
                                move || f()
                            })
                            .child(
                                text(if self.is_edit { "Save" } else { "Add" })
                                    .text_size(11.5)
                                    .font_weight(500)
                                    .text_color(on_inverse()),
                            ),
                    ),
            );

        Modal {
            title: if self.is_edit {
                "Edit Server".to_string()
            } else {
                "Add Server".to_string()
            },
            width: 520.0,
            content: body,
            footer,
            on_close: self.on_close.clone(),
        }
    }
}

/// The "pair a phone" modal: a pairing code the phone app accepts. The GPUI
/// original also drew the grant's QR code; zgx 0.2.1 exposes no PNG decoder,
/// so the code itself is what the phone can type.
pub struct PairDeviceModal {
    /// The grant waiting to be redeemed.
    pub grant: Option<PairingGrantData>,
    /// This device's record on the server, when it is paired.
    pub this_device: Option<ServerDevice>,
    /// The server's failure text, shown verbatim.
    pub error: Option<String>,
    pub on_close: Rc<dyn Fn()>,
    pub on_refresh: Rc<dyn Fn()>,
    /// Forget this device's own credential.
    pub on_unpair: Rc<dyn Fn()>,
}

impl PairDeviceModal {
    pub fn modal(&self) -> Modal {
        let mut body = column()
            .gap(12.)
            .child(
                text("Scan this with the Console app. It works once.")
                    .text_size(12.)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            )
            .child(
                row().justify_center().child(
                    div()
                        .p(10.)
                        .rounded(8.)
                        .bg(Themed::Value(rgb(0xFFFFFF)))
                        .items_center()
                        .justify_center()
                        .child(
                            text("QR code unavailable in this port")
                                .text_size(11.)
                                .text_color(rgb(0x242424)),
                        ),
                ),
            );

        if let Some(grant) = &self.grant {
            body = body.child(
                column()
                    .gap(4.)
                    .child(
                        text("Or type this code")
                            .text_size(11.5)
                            .font_weight(500)
                            .text_color(t("console.text_secondary")),
                    )
                    .child(
                        text(grant.grant.clone())
                            .text_size(16.)
                            .font_weight(600)
                            .text_color(t("console.text")),
                    ),
            );
        } else {
            body = body.child(
                text("Making a code...")
                    .text_size(12.)
                    .text_color(t("console.text_secondary")),
            );
        }

        if let Some(error) = &self.error {
            body = body.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(danger()),
            );
        }

        // "Unpair this device" belongs to this modal's own state, so it sits
        // above the action row; the shell's footer slot holds both.
        let mut footer_wrapper = column().gap(12.);
        if self.this_device.is_some() {
            footer_wrapper = footer_wrapper.child(
                button()
                    .px(8.)
                    .py(4.)
                    .rounded(5.)
                    .border(1.)
                    .border_color(border_strong())
                    .bg(t("console.raised"))
                    .cursor(Cursor::Pointer)
                    .hover(|s| s.bg(t("console.overlay")))
                    .on_click({
                        let f = self.on_unpair.clone();
                        move || f()
                    })
                    .child(
                        text("Unpair this device")
                            .text_size(11.5)
                            .text_color(t("console.text_secondary")),
                    ),
            );
        }

        footer_wrapper = footer_wrapper.child(
            row()
                .items_center()
                .justify_end()
                .gap(8.)
                .child(
                    button()
                        .px(8.)
                        .py(4.)
                        .rounded(5.)
                        .border(1.)
                        .border_color(border_strong())
                        .bg(t("console.raised"))
                        .cursor(Cursor::Pointer)
                        .hover(|s| s.bg(t("console.overlay")))
                        .on_click({
                            let f = self.on_refresh.clone();
                            move || f()
                        })
                        .child(
                            text("Make a new code")
                                .text_size(11.5)
                                .text_color(t("console.text")),
                        ),
                )
                .child(
                    button()
                        .px(10.)
                        .py(4.)
                        .rounded(5.)
                        .bg(t("console.accent"))
                        .cursor(Cursor::Pointer)
                        .hover(|s| s.opacity(0.9))
                        .on_click({
                            let f = self.on_close.clone();
                            move || f()
                        })
                        .child(
                            text("Done")
                                .text_size(11.5)
                                .font_weight(500)
                                .text_color(on_inverse()),
                        ),
                ),
        );

        Modal {
            title: "Pair a Phone".to_string(),
            width: 360.0,
            content: body,
            footer: footer_wrapper,
            on_close: self.on_close.clone(),
        }
    }
}
