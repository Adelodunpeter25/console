use super::kit::{button, input_box, led, note, remove_button, row, row_text};
use crate::input::ComposerInput;
use crate::theme::Theme;
use console_core::types::ProviderCredentialStatus;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, Entity, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px,
};
use std::rc::Rc;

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
#[derive(IntoElement)]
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
    /// Present only while the form is open.
    pub key_input: Option<Entity<ComposerInput>>,
    pub on_toggle_form: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_submit: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    pub on_remove: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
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

impl RenderOnce for ApiKeyProviderSection {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);

        let state = KeyRowState::from_status(self.status.as_ref(), self.busy);
        let configured = state.configured;
        let status_text = state.status_text.to_string();
        let status_color = if configured {
            theme.success
        } else {
            theme.text_ghost
        };

        let pid = self.provider_id.clone();
        let line = if self.description.is_empty() {
            status_text
        } else {
            format!("{status_text} · {}", self.description)
        };

        let on_toggle = self.on_toggle_form.clone();
        let header = row(&theme, 0)
            .child(led(status_color))
            .child(row_text(
                &theme,
                self.display_name.clone(),
                line,
                theme.text_secondary,
            ))
            .when(state.can_remove, |el| {
                let on_remove = self.on_remove.clone();
                el.child(remove_button(
                    &theme,
                    ElementId::from(format!("btn-apikey-remove-{pid}")),
                    "Remove",
                    move |window, cx| (on_remove)(window, cx),
                ))
            })
            .child(button(
                &theme,
                ElementId::from(format!("btn-apikey-{pid}")),
                if configured { "Replace" } else { "Add key" },
                false,
                move |window, cx| (on_toggle)(window, cx),
            ));

        let form = self
            .key_input
            .clone()
            .filter(|_| self.form_open)
            .map(|input| {
                let submit_input = input.clone();
                let on_submit = self.on_submit.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(16.0))
                    .pb(px(12.0))
                    .child(input_box(&theme, input).flex_1())
                    .child(button(
                        &theme,
                        ElementId::from(format!("btn-apikey-save-{pid}")),
                        "Save",
                        true,
                        move |window, cx| {
                            let key = submit_input.read(cx).content().to_string();
                            if !key.trim().is_empty() {
                                (on_submit)(key.trim().to_string(), window, cx);
                            }
                        },
                    ))
            });

        div()
            .flex()
            .flex_col()
            .child(header)
            .children(form)
            .when_some(self.error, |el, error| {
                el.child(note(&theme, error).px(px(16.0)).pb(px(12.0)))
            })
            .into_any_element()
    }
}
