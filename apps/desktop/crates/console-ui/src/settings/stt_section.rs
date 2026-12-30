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
use super::kit::{button, led, note, quiet_button, remove_button, row, row_text, tag};
use crate::input::ComposerInput;
use crate::theme::Theme;
use console_core::types::SttStatus;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderOnce, Styled, Window, div, px,
};
use std::rc::Rc;

fn tinyasr_state_label(status: Option<&console_core::types::SttStatus>) -> String {
    let Some(status) = status else { return String::new() };
    match status.tinyasr_state.as_deref() {
        Some("downloading") => format!("Downloading model \u{2026} {}%", status.tinyasr_percent.unwrap_or(0)),
        Some("error") => "Model download failed \u{2014} see Integrations".to_string(),
        Some("ready") => "Ready".to_string(),
        _ => String::new(),
    }
}

pub fn stt_provider_name(provider: &str) -> &'static str {
    match provider {
        "groq" => "Groq",
        "openai" => "OpenAI",
        "tinyasr" => "TinyASR",
        _ => "Cloudflare",
    }
}

/// First provider without a stored account, so "Add" opens the sheet on a
/// useful tab. All three configured falls back to Cloudflare (replacing its
/// key through the same sheet is still allowed).
fn next_unconfigured_provider(accounts: &[console_core::types::SttAccountStatus]) -> String {
    for provider in ["cloudflare", "groq", "openai", "tinyasr"] {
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
            "Add a Cloudflare, Groq, OpenAI credential, or TinyASR (free, no key — model installs from Integrations), to dictate recordings into text."
                .to_string()
        };

        let status_color = if busy || configured {
            theme.success
        } else {
            theme.text_ghost
        };

        let account_rows = accounts.iter().map(|account| {
            let provider = account.provider.clone();
            let name = stt_provider_name(&provider);
            let is_env = account.source.as_deref() == Some("env");
            let is_active = account.active;
            let use_provider = provider.clone();
            let replace_provider = provider.clone();
            let on_use = self.on_use.clone();
            let on_connect = self.on_connect.clone();

            row(&theme, 1)
                .min_h(px(46.0))
                .pl(px(38.0))
                .child(row_text(&theme, name, "", theme.text_secondary))
                .when(is_env, |el| {
                    el.child(tag(&theme, "Environment", theme.text_secondary))
                })
                .when(is_active, |el| {
                    el.child(tag(&theme, "Active", theme.success))
                })
                .when(is_active && provider == "tinyasr", |el| {
                    el.child(tag(&theme, tinyasr_state_label(self.status.as_ref()), theme.text_secondary))
                })
                .when(!is_active, |el| {
                    el.child(quiet_button(
                        &theme,
                        ElementId::from(format!("stt-use-{provider}")),
                        if busy { "Using…" } else { "Use" },
                        move |window, cx| {
                            if !busy {
                                (on_use)(use_provider.clone(), window, cx);
                            }
                        },
                    ))
                })
                .when(!is_env && !busy, |el| {
                    el.child(quiet_button(
                        &theme,
                        ElementId::from(format!("stt-replace-{provider}")),
                        "Replace",
                        move |window, cx| (on_connect)(replace_provider.clone(), window, cx),
                    ))
                })
        });

        let connect = (!busy && !(configured && from_env)).then(|| {
            let connect_provider = next_unconfigured_provider(&accounts);
            let on_connect = self.on_connect.clone();
            button(
                &theme,
                "btn-stt-connect",
                if configured { "Add" } else { "Connect" },
                false,
                move |window, cx| (on_connect)(connect_provider.clone(), window, cx),
            )
        });
        let disconnect = (!busy && configured && !from_env).then(|| {
            let on_disconnect = self.on_disconnect.clone();
            remove_button(
                &theme,
                "btn-stt-disconnect",
                "Disconnect all",
                move |window, cx| (on_disconnect)(window, cx),
            )
        });

        div()
            .flex()
            .flex_col()
            .child(
                row(&theme, 0)
                    .child(led(status_color))
                    .child(row_text(
                        &theme,
                        "Speech to text",
                        format!("{status_text} · {detail_text}"),
                        theme.text_secondary,
                    ))
                    .children(disconnect)
                    .children(connect),
            )
            .children(account_rows)
            .when_some(self.error, |el, error| {
                el.child(note(&theme, error).px(px(16.0)).pb(px(12.0)))
            })
            .into_any_element()
    }
}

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
                    .child(tab("openai", "OpenAI", provider == "openai"))
                    .child(tab("tinyasr", "TinyASR", provider == "tinyasr")),
            )
            .children((provider == "cloudflare").then(|| {
                field("Cloudflare account ID", self.account_input.clone())
            }))
            .child(if provider == "tinyasr" {
                div()
                    .text_size(px(11.5))
                    .text_color(theme.text_secondary)
                    .child("Free on this server — no API key. The English model (~32 MB) downloads to the server from Settings \u{2192} Integrations; while it downloads the mic stays muted \u{2014} there is no cloud fallback.")
            } else if provider == "cloudflare" {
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
