//! Speech-to-text account rows for the Providers settings page.
//!
//! Deliberately separate from the LLM provider rows above it. Those
//! authenticate through a browser OAuth flow; speech-to-text stores a
//! Cloudflare, Groq or OpenAI key on the server for transcription. The flows have
//! nothing else in common, and merging them would imply a browser round-trip
//! that a pasted key does not need.
//!
//! The key is entered in [`SttConfigModal`] — a modal, not an inline form —
//! because the provider choice and labelled fields read better as a dialog.
//! Neither input is held anywhere after submission: both are cleared as soon
//! as Connect is clicked, and the status payload never carries a key.
//!
//! An environment-supplied account is not ours to remove; its row hides the
//! replace action, like the API-key rows do.

use super::Modal;
use crate::input::ComposerInput;
use crate::theme::Theme;
use console_core::types::SttStatus;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderOnce, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::rc::Rc;

pub fn stt_provider_name(provider: &str) -> &'static str {
    match provider {
        "groq" => "Groq",
        "openai" => "OpenAI",
        _ => "Cloudflare",
    }
}

/// First provider without a stored account, so "Add" opens the sheet on a
/// useful tab. All three configured falls back to Cloudflare (replacing its
/// key through the same sheet is still allowed).
fn next_unconfigured_provider(accounts: &[console_core::types::SttAccountStatus]) -> String {
    for provider in ["cloudflare", "groq", "openai"] {
        if !accounts.iter().any(|account| account.provider == provider) {
            return provider.to_string();
        }
    }
    "cloudflare".to_string()
}

#[derive(IntoElement)]
pub struct SttSection {
    pub status: Option<SttStatus>,
    /// True while a credential is being saved, switched or removed.
    pub busy: bool,
    /// Server-authored failure text for a disconnect, shown verbatim.
    /// Submit errors render inside the modal instead.
    pub error: Option<String>,
    /// Opens the connect sheet with the chosen provider preselected.
    pub on_connect: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    /// Removes every stored STT credential; environment credentials survive.
    pub on_disconnect: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    /// Switches the active provider without resending its key.
    pub on_use: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
}

impl RenderOnce for SttSection {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);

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
        let active_provider = accounts
            .iter()
            .find(|account| account.active)
            .map(|account| account.provider.clone());
        let from_env = accounts
            .iter()
            .find(|account| account.active)
            .and_then(|account| account.source.as_deref())
            == Some("env");

        let busy = self.busy;
        let on_connect = self.on_connect.clone();
        let on_disconnect = self.on_disconnect.clone();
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
            "Add a Cloudflare, Groq or OpenAI credential to dictate recordings into text."
                .to_string()
        };

        let status_color = if busy || configured {
            theme.accent
        } else {
            theme.text_ghost
        };

        let account_rows = accounts.iter().enumerate().map(|(index, account)| {
            let provider = account.provider.clone();
            let name = stt_provider_name(&provider);
            let is_env = account.source.as_deref() == Some("env");
            let is_active = account.active;
            let use_provider = provider.clone();
            let replace_provider = provider.clone();
            let on_use = on_use.clone();
            let on_connect = on_connect.clone();

            div()
                .id(ElementId::from(format!("stt-account-{provider}")))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .pt(px(if index == 0 { 2.0 } else { 8.0 }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(theme.text)
                                .child(name.to_string()),
                        )
                        .children(is_env.then(|| {
                            div()
                                .text_size(px(10.0))
                                .text_color(theme.text_tertiary)
                                .child("Environment")
                        }))
                        .children(is_active.then(|| {
                            div()
                                .text_size(px(10.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.accent)
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(theme.overlay_strong)
                                .child("ACTIVE")
                        })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .children((!is_active).then(|| {
                            let provider = use_provider.clone();
                            let on_use = on_use.clone();
                            div()
                                .id(ElementId::from(format!("stt-use-{use_provider}")))
                                .text_size(px(11.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(if busy {
                                    theme.text_ghost
                                } else {
                                    theme.text_secondary
                                })
                                .cursor_pointer()
                                .hover(|s| s.text_color(theme.accent))
                                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                    cx.stop_propagation();
                                    if !busy {
                                        (on_use)(provider.clone(), window, cx);
                                    }
                                })
                                .child(if busy { "Using..." } else { "Use" })
                        }))
                        .children((!is_env && !busy).then(|| {
                            let provider = replace_provider.clone();
                            let on_connect = on_connect.clone();
                            div()
                                .id(ElementId::from(format!("stt-replace-{replace_provider}")))
                                .text_size(px(11.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme.text_secondary)
                                .cursor_pointer()
                                .hover(|s| s.text_color(theme.text))
                                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                    cx.stop_propagation();
                                    (on_connect)(provider.clone(), window, cx);
                                })
                                .child("Replace")
                        })),
                )
        });

        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child("Speech to Text"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.text_secondary)
                            .child(
                                "Transcribes recordings with a server-side model from Cloudflare, Groq or OpenAI.",
                            ),
                    ),
            )
            .child(
                div()
                    .p(px(12.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.surface)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div().w(px(8.0)).h(px(8.0)).rounded_full().bg(status_color),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(13.5))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text)
                                                    .child(status_text),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(theme.text_tertiary)
                                                    .child(detail_text),
                                            ),
                                    ),
                            )
                            .child({
                                if busy || (configured && from_env) {
                                    div().into_any_element()
                                } else {
                                    let on_connect = on_connect.clone();
                                    let connect_provider = next_unconfigured_provider(&accounts);
                                    let connect = div()
                                        .id("btn-stt-connect")
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(theme.border_strong)
                                        .bg(theme.raised)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(theme.overlay))
                                        .active(|s| s.bg(theme.overlay_strong))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |_event, window, cx| {
                                                cx.stop_propagation();
                                                (on_connect)(connect_provider.clone(), window, cx);
                                            },
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(theme.text)
                                                .child(if configured { "Add" } else { "Connect" }),
                                        );

                                    if configured {
                                        let on_disconnect = on_disconnect.clone();
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(connect)
                                            .child(
                                                div()
                                                    .id("btn-stt-disconnect")
                                                    .px(px(10.0))
                                                    .py(px(5.0))
                                                    .rounded(px(6.0))
                                                    .border_1()
                                                    .border_color(theme.border_strong)
                                                    .bg(theme.raised)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(theme.overlay))
                                                    .active(|s| s.bg(theme.overlay_strong))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, window, cx| {
                                                            cx.stop_propagation();
                                                            (on_disconnect)(window, cx);
                                                        },
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(theme.text)
                                                            .child("Disconnect all"),
                                                    ),
                                            )
                                            .into_any_element()
                                    } else {
                                        connect.into_any_element()
                                    }
                                }
                            }),
                    )
                    .children(account_rows)
            )
            .child(match self.error.clone() {
                Some(error) => div()
                    .text_size(px(11.5))
                    .text_color(theme.text_secondary)
                    .child(error)
                    .into_any_element(),
                None => div().into_any_element(),
            })
            .into_any_element()
    }
}

/// The Connect dialog, rendered in the shared settings modal shell above the
/// whole window. Both inputs arrive empty each time it opens; on Connect the
/// caller reads them, hands them to the server, and clears them.
#[derive(IntoElement)]
pub struct SttConfigModal {
    pub provider: String,
    pub on_provider: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    pub account_input: Option<Entity<ComposerInput>>,
    pub key_input: Option<Entity<ComposerInput>>,
    pub busy: bool,
    pub error: Option<String>,
    pub on_close: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_save: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl RenderOnce for SttConfigModal {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let busy = self.busy;
        let provider = self.provider.clone();

        let field = |label: &'static str, input: Option<Entity<ComposerInput>>| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child(label),
                )
                .child(
                    div()
                        .p(px(6.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.canvas)
                        .child(match input {
                            Some(input) => input.into_any_element(),
                            None => div().into_any_element(),
                        }),
                )
        };

        let tab = |id: &'static str, label: &'static str, selected: bool| {
            let value = id.to_string();
            let on_provider = self.on_provider.clone();
            div()
                .id(ElementId::from(format!("stt-provider-{id}")))
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(5.0))
                .bg(if selected {
                    theme.overlay_strong
                } else {
                    theme.raised
                })
                .cursor_pointer()
                .hover(|s| s.bg(theme.overlay))
                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                    cx.stop_propagation();
                    (on_provider)(value.clone(), window, cx);
                })
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(if selected {
                            theme.accent
                        } else {
                            theme.text_secondary
                        })
                        .child(label),
                )
        };

        let content = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(tab("cloudflare", "Cloudflare", provider == "cloudflare"))
                    .child(tab("groq", "Groq", provider == "groq"))
                    .child(tab("openai", "OpenAI", provider == "openai")),
            )
            .children((provider == "cloudflare").then(|| {
                field("Cloudflare account ID", self.account_input.clone())
            }))
            .child(if provider == "cloudflare" {
                field("Cloudflare API token", self.key_input.clone())
            } else if provider == "openai" {
                field("OpenAI API key", self.key_input.clone())
            } else {
                field("Groq API key", self.key_input.clone())
            })
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.text_tertiary)
                    .child(
                        "Stored on this server only. The key is never shown again — to replace it, connect again with the same provider.",
                    ),
            )
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme.danger)
                        .child(error),
                )
            });

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child({
                let on_close = self.on_close.clone();
                div()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(theme.border_strong)
                    .bg(theme.raised)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.overlay))
                    .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                        cx.stop_propagation();
                        (on_close)(window, cx);
                    })
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text_secondary)
                            .child("Cancel"),
                    )
            })
            .child({
                let on_save = self.on_save.clone();
                div()
                    .id("btn-stt-modal-connect")
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .when(!busy, |el| {
                        el.bg(theme.accent)
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.9))
                    })
                    .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                        if busy {
                            return;
                        }
                        cx.stop_propagation();
                        (on_save)(window, cx);
                    })
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.on_inverse)
                            .child(if busy { "Connecting..." } else { "Connect" }),
                    )
            });

        Modal {
            title: "Connect Speech to Text".to_string(),
            width: 420.0,
            content: content.into_any_element(),
            footer: footer.into_any_element(),
            on_close: self.on_close.clone(),
        }
    }
}
