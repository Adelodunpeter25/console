//! GitHub account row for the Providers settings page.
//!
//! Deliberately separate from the LLM provider rows above it. Those
//! authenticate through a browser OAuth flow; GitHub uses a pasted personal
//! access token, because its token exists for the git CLI on the server host
//! (private repos) rather than for chat. The two flows have nothing else in
//! common, and merging them would imply a browser round-trip that a PAT does
//! not need.
//!
//! The token is held only in the caller's input entity while it is being
//! submitted, then cleared. Nothing here retains it.

use super::kit::{button, input_box, led, note, row, row_text};
use crate::theme::Theme;
use console_core::types::GitHubAuthStatus;
use gpui::prelude::FluentBuilder;
use gpui::{App, Entity, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px};
use std::rc::Rc;

use crate::input::ComposerInput;

#[derive(IntoElement)]
pub struct GitHubSection {
    pub status: Option<GitHubAuthStatus>,
    /// True while a PAT is being validated or a disconnect is in flight.
    pub busy: bool,
    /// Whether the token input is showing.
    pub form_open: bool,
    /// Server-authored failure text, displayed verbatim.
    pub error: Option<String>,
    /// Present only while the form is open.
    pub token_input: Option<Entity<ComposerInput>>,
    pub on_toggle_form: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_submit: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    pub on_disconnect: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl RenderOnce for GitHubSection {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);

        // `connected` is an optional bool on the wire: the server always sends
        // it, but an absent key must read as "not connected" rather than
        // panicking on an unwrap.
        let connected = self.status.as_ref().and_then(|s| s.connected) == Some(true);
        let username = self
            .status
            .as_ref()
            .and_then(|s| s.username.clone())
            .filter(|u| !u.trim().is_empty());
        let scopes = self
            .status
            .as_ref()
            .map(|s| s.scopes.clone())
            .unwrap_or_default();

        let busy = self.busy;
        let form_open = self.form_open;

        let status_text = if busy {
            "Working...".to_string()
        } else if connected {
            match &username {
                Some(name) => format!("Connected as @{name}"),
                None => "Connected".to_string(),
            }
        } else {
            "Not connected".to_string()
        };

        // Scopes are only worth a second line when there are any; a
        // fine-grained token legitimately returns none.
        let detail_text = if connected && !scopes.is_empty() {
            format!("Scopes: {}", scopes.join(", "))
        } else if connected {
            "Used by git to clone private repositories.".to_string()
        } else {
            "Add a personal access token so git can clone private repositories.".to_string()
        };

        let status_color = if busy || connected {
            theme.success
        } else {
            theme.text_ghost
        };

        let label = if busy {
            "Working…"
        } else if connected {
            "Disconnect"
        } else if form_open {
            "Cancel"
        } else {
            "Connect"
        };
        let on_toggle = self.on_toggle_form.clone();
        let on_disconnect = self.on_disconnect.clone();
        let header = row(&theme, 0)
            .child(led(status_color))
            .child(row_text(
                &theme,
                "GitHub",
                format!("{status_text} · {detail_text}"),
                theme.text_secondary,
            ))
            .child(
                button(
                    &theme,
                    "btn-github-action",
                    label,
                    false,
                    move |window, cx| {
                        if busy {
                        } else if connected {
                            (on_disconnect)(window, cx);
                        } else {
                            (on_toggle)(window, cx);
                        }
                    },
                )
                .when(busy, |el| el.opacity(0.5)),
            );

        let form = self
            .token_input
            .clone()
            .filter(|_| form_open && !connected)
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
                        "btn-github-connect",
                        "Connect",
                        true,
                        move |window, cx| {
                            // The caller takes the token and drops it once the
                            // request completes. Nothing here keeps a copy.
                            let token = submit_input.read(cx).content().to_string();
                            (on_submit)(token, window, cx);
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
