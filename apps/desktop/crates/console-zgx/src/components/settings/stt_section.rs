//! The speech-to-text section and its connect dialog, as GPUI `stt_section.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/stt_section.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use console_core::SttStatus;
use std::rc::Rc;
use zgx::{compose::View, reactive::Signal, scene::Color, theme::Themed};

/// Speech-to-text account rows for the Providers settings page.
///
/// Deliberately separate from the LLM provider rows above it. Those
/// authenticate through a browser OAuth flow; speech-to-text stores a
/// Cloudflare or Groq key on the server for transcription. The two flows have
/// nothing else in common, and merging them would imply a browser round-trip
/// that a pasted key does not need.
///
/// The key is entered in [`SttConfigModal`] — a modal, not an inline form —
/// because the provider choice and labelled fields read better as a dialog.
/// Neither input is held anywhere after submission: both are cleared as soon
/// as Connect is clicked, and the status payload never carries a key.
///
/// An environment-supplied account is not ours to remove; its row hides the
/// replace action, like the API-key rows do.
pub fn stt_provider_name(provider: &str) -> &'static str {
    if provider == "groq" {
        "Groq"
    } else {
        "Cloudflare"
    }
}

pub struct SttSection {
    pub status: Option<SttStatus>,
    /// True while a credential is being saved, switched or removed.
    pub busy: bool,
    /// Server-authored failure text for a disconnect, shown verbatim.
    /// Submit errors render inside the modal instead.
    pub error: Option<String>,
    /// Opens the connect sheet with the chosen provider preselected.
    pub on_connect: Rc<dyn Fn(String)>,
    /// Removes every stored STT credential; environment credentials survive.
    pub on_disconnect: Rc<dyn Fn()>,
    /// Switches the active provider without resending its key.
    pub on_use: Rc<dyn Fn(String)>,
}

impl SttSection {
    pub fn view(&self) -> View {
        // `configured` is an optional bool on the wire: the server always
        // sends it, but an absent key must read as "not connected" rather
        // than panicking on an unwrap.
        let configured = self.status.as_ref().and_then(|s| s.configured) == Some(true);
        let accounts = self
            .status
            .as_ref()
            .map(|s| s.accounts.clone())
            .unwrap_or_default();
        let model = self
            .status
            .as_ref()
            .map(|s| s.model.clone())
            .unwrap_or_default();
        let active = accounts.iter().find(|account| account.active);
        let active_provider = active.map(|account| account.provider.clone());
        let from_env = active.and_then(|account| account.source.as_deref()) == Some("env");

        let busy = self.busy;
        let on_connect = self.on_connect.clone();
        let on_use = self.on_use.clone();

        let status_text = if busy {
            "Working...".to_string()
        } else if configured {
            "Connected".to_string()
        } else {
            "Not connected".to_string()
        };

        let detail_text = if configured && from_env {
            "Configured through the server environment.".to_string()
        } else if configured {
            let name = active_provider
                .as_deref()
                .map(stt_provider_name)
                .unwrap_or("a provider");
            format!("Active: {name} — transcribes recordings with {model}.")
        } else {
            "Add a Cloudflare or Groq credential to dictate recordings into text.".to_string()
        };

        let status_color = if busy || configured {
            t("console.accent")
        } else {
            t("console.text_ghost")
        };

        let card = column()
            .p(12.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .gap(10.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .gap(10.)
                            .items_center()
                            .child(status_dot(status_color))
                            .child(
                                column()
                                    .gap(2.)
                                    .child(
                                        text(status_text)
                                            .text_size(13.5)
                                            .font_weight(500)
                                            .text_color(t("console.text")),
                                    )
                                    .child(
                                        text(detail_text)
                                            .text_size(11.5)
                                            .text_wrap(true)
                                            .text_color(t("console.text_tertiary")),
                                    ),
                            ),
                    )
                    .child(if busy || (configured && from_env) {
                        div()
                    } else if configured {
                        ghost_button("Disconnect all", {
                            let f = self.on_disconnect.clone();
                            move || f()
                        })
                    } else {
                        ghost_button("Connect", {
                            let on_connect = on_connect.clone();
                            move || on_connect("cloudflare".to_string())
                        })
                    }),
            )
            .children(accounts.iter().enumerate().map(|(index, account)| {
                let provider = account.provider.clone();
                let name = stt_provider_name(&provider);
                let is_env = account.source.as_deref() == Some("env");
                let is_active = account.active;

                let account_row = row()
                    .items_center()
                    .justify_between()
                    .gap(8.)
                    .pt(if index == 0 { 2. } else { 8. })
                    .child(
                        row()
                            .gap(8.)
                            .items_center()
                            .child(text(name).text_size(12.5).text_color(t("console.text")))
                            .children(is_env.then(|| {
                                text("Environment")
                                    .text_size(10.)
                                    .text_color(t("console.text_tertiary"))
                            }))
                            .children(is_active.then(|| {
                                text("ACTIVE")
                                    .text_size(10.)
                                    .font_weight(600)
                                    .px(5.)
                                    .py(1.)
                                    .rounded(4.)
                                    .bg(t("console.overlay_strong"))
                                    .text_color(t("console.accent"))
                            })),
                    )
                    .child(
                        row()
                            .gap(10.)
                            .items_center()
                            .children((!is_active).then(|| {
                                text_action(
                                    if busy { "Using..." } else { "Use" },
                                    if busy {
                                        t("console.text_ghost")
                                    } else {
                                        t("console.text_secondary")
                                    },
                                    {
                                        let on_use = on_use.clone();
                                        let provider = provider.clone();
                                        move || {
                                            if !busy {
                                                on_use(provider.clone());
                                            }
                                        }
                                    },
                                )
                            }))
                            .children((!is_env && !busy).then(|| {
                                text_action("Replace", t("console.text_secondary"), {
                                    let on_connect = on_connect.clone();
                                    let provider = provider.clone();
                                    move || on_connect(provider.clone())
                                })
                            })),
                    );
                account_row
            }));

        let mut section = column()
            .gap(16.)
            .child(page_header(
                "Speech to Text",
                "Transcribes recordings with a server-side Whisper model from Cloudflare or Groq.",
            ))
            .child(card);
        if let Some(error) = &self.error {
            section = section.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            );
        }
        section
    }
}

/// The Connect dialog, rendered in the shared settings modal shell above the
/// whole window. Both inputs arrive empty each time it opens; on Connect the
/// caller reads them, hands them to the server, and clears them.
pub struct SttConfigModal {
    pub provider: String,
    pub on_provider: Rc<dyn Fn(String)>,
    pub account_input: Signal<String>,
    pub key_input: Signal<String>,
    pub busy: bool,
    pub error: Option<String>,
    pub on_close: Rc<dyn Fn()>,
    pub on_save: Rc<dyn Fn()>,
}

impl SttConfigModal {
    pub fn modal(&self) -> Modal {
        let provider = self.provider.clone();
        let is_cloudflare = provider == "cloudflare";

        let tab = |id: &'static str, label: &'static str, selected: bool| {
            let value = id.to_string();
            let on_provider = self.on_provider.clone();
            button()
                .px(10.)
                .py(4.)
                .rounded(5.)
                .bg(if selected {
                    t("console.overlay_strong")
                } else {
                    t("console.raised")
                })
                .cursor(Cursor::Pointer)
                .hover(|s| s.bg(t("console.overlay")))
                .on_click(move || on_provider(value.clone()))
                .child(
                    text(label)
                        .text_size(11.5)
                        .font_weight(500)
                        .text_color(if selected {
                            t("console.accent")
                        } else {
                            t("console.text_secondary")
                        }),
                )
        };

        let mut content = column().gap(10.).child(
            row()
                .gap(8.)
                .child(tab("cloudflare", "Cloudflare", is_cloudflare))
                .child(tab("groq", "Groq", !is_cloudflare)),
        );
        if is_cloudflare {
            content = content.child(labeled_field("Cloudflare account ID", &self.account_input));
            content = content.child(labeled_field("Cloudflare API token", &self.key_input));
        } else {
            content = content.child(labeled_field("Groq API key", &self.key_input));
        }
        content = content.child(
            text(
                "Stored on this server only. The key is never shown again — to replace it, connect again with the same provider.",
            )
            .text_size(11.)
            .text_wrap(true)
            .text_color(t("console.text_tertiary")),
        );
        if let Some(error) = &self.error {
            content = content.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(danger()),
            );
        }

        let footer = row()
            .items_center()
            .justify_end()
            .gap(8.)
            .child(
                button()
                    .px(10.)
                    .py(4.)
                    .rounded(5.)
                    .border(1.)
                    .border_color(border_strong())
                    .bg(t("console.raised"))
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
                    .cursor(Cursor::Pointer)
                    .bg(if self.busy {
                        Themed::Value(Color(0, 0, 0, 0))
                    } else {
                        t("console.accent")
                    })
                    .hover(|s| if self.busy { s } else { s.opacity(0.9) })
                    .on_click({
                        let busy = self.busy;
                        let on_save = self.on_save.clone();
                        move || {
                            if !busy {
                                on_save();
                            }
                        }
                    })
                    .child(
                        text(if self.busy {
                            "Connecting..."
                        } else {
                            "Connect"
                        })
                        .text_size(11.5)
                        .font_weight(500)
                        .text_color(on_inverse()),
                    ),
            );

        Modal {
            title: "Connect Speech to Text".to_string(),
            width: 420.0,
            content,
            footer,
            on_close: self.on_close.clone(),
        }
    }
}
