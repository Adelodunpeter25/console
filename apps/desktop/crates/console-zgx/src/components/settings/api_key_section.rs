//! Pasted-key provider accounts, as GPUI `api_key_section.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/api_key_section.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use console_core::ProviderCredentialStatus;
use std::rc::Rc;
use zgx::{compose::View, reactive::Signal};

/// A provider whose credential is a key the user pastes once, rather than an
/// OAuth session the server renews. Rendered in place of the login button when
/// the catalog reports `auth_method == "api-key"`.
///
/// Three states, because the third one matters:
///  - no key: the provider still works on its free tier, so the row says so
///    rather than implying something is broken;
///  - key stored: "Using your API key";
///  - key from the server's environment: removing it here cannot take effect,
///    so no remove button is offered — one that appeared to work and changed
///    nothing would be worse than none.
///
/// The key is read out of the input at submit time and handed to the caller,
/// which drops it; nothing on this side keeps a copy.
pub struct ApiKeyProviderSection {
    pub provider_id: String,
    pub display_name: String,
    pub description: String,
    pub status: Option<ProviderCredentialStatus>,
    /// True while the key is being saved or removed.
    pub busy: bool,
    /// Whether the key input is showing.
    pub form_open: bool,
    /// Server-authored failure text, displayed verbatim.
    pub error: Option<String>,
    /// The typed key, read at submit time.
    pub key_input: Signal<String>,
    pub on_toggle_form: Rc<dyn Fn()>,
    pub on_submit: Rc<dyn Fn(String)>,
    pub on_remove: Rc<dyn Fn()>,
}

/// What a key row should say and offer, derived from the server's status.
///
/// Split out of the render fn because the interesting part is not drawing it:
/// it is that "a key is configured" and "a key is configured *here*" are
/// different claims. A key from the server's environment survives a remove, so
/// `can_remove` is false even though `configured` is true — a disconnect button
/// that appeared to work and changed nothing would be worse than none.
#[derive(Debug, PartialEq, Eq)]
pub struct KeyRowState {
    pub configured: bool,
    pub from_env: bool,
    /// True only when this client can actually take the key away.
    pub can_remove: bool,
    pub status_text: &'static str,
}

impl KeyRowState {
    pub fn from_status(status: Option<&ProviderCredentialStatus>, busy: bool) -> Self {
        // Both fields are explicit-presence on the wire. The server always
        // sends `configured`, but an absent key must read as "not configured"
        // rather than being treated as true.
        let configured = status.and_then(|s| s.configured) == Some(true);
        let from_env = status.and_then(|s| s.source.as_deref()) == Some("env");

        let status_text = if busy {
            "Saving..."
        } else if from_env {
            "Using API key from server environment"
        } else if configured {
            "Using your API key"
        } else {
            "Using the free tier"
        };

        Self {
            configured,
            from_env,
            can_remove: configured && !from_env,
            status_text,
        }
    }
}

impl ApiKeyProviderSection {
    pub fn view(&self) -> View {
        let state = KeyRowState::from_status(self.status.as_ref(), self.busy);
        let configured = state.configured;
        let status_color = if configured {
            t("console.accent")
        } else {
            t("console.text_ghost")
        };

        let mut row = column()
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
                                        text(self.display_name.clone())
                                            .text_size(13.5)
                                            .font_weight(500)
                                            .text_color(t("console.text")),
                                    )
                                    .child(
                                        text(state.status_text)
                                            .text_size(11.5)
                                            .text_color(t("console.text_tertiary")),
                                    ),
                            ),
                    )
                    .child(
                        row()
                            .gap(8.)
                            .items_center()
                            // An env-supplied key is not ours to remove.
                            .children(state.can_remove.then(|| {
                                ghost_button("Remove", {
                                    let f = self.on_remove.clone();
                                    move || f()
                                })
                            }))
                            .child(ghost_button(
                                if configured { "Replace" } else { "Add key" },
                                {
                                    let f = self.on_toggle_form.clone();
                                    move || f()
                                },
                            )),
                    ),
            );

        if !self.description.is_empty() {
            row = row.child(
                text(self.description.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(t("console.text_tertiary")),
            );
        }

        // A failed credentials fetch renders as "Add key" — indistinguishable
        // from "no key stored" unless the failure is shown even with the
        // form closed.
        if let Some(error) = &self.error {
            row = row.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            );
        }

        if self.form_open {
            row = row
                .child(
                    text_input("API key", self.key_input.clone())
                        .w_full()
                        .p(6.)
                        .rounded(6.)
                        .border(1.)
                        .border_color(t("console.border"))
                        .bg(t("console.canvas"))
                        .text_size(12.)
                        .text_color(t("console.text")),
                )
                .child(accent_button("Save", {
                    let on_submit = self.on_submit.clone();
                    let key_input = self.key_input.clone();
                    move || {
                        // Read the key out of the input at click time and
                        // hand ownership to the caller, which drops it once
                        // the request completes.
                        let key = key_input.get().trim().to_string();
                        if !key.is_empty() {
                            on_submit(key);
                        }
                    }
                }));
        }

        row
    }
}
