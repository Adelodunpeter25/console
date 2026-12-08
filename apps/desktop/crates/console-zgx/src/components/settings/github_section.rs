//! The GitHub token section, as GPUI `github_section.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/github_section.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use console_core::GitHubAuthStatus;
use std::rc::Rc;
use zgx::{compose::View, reactive::Signal};

/// GitHub account row for the Providers settings page.
///
/// Deliberately separate from the LLM provider rows above it. Those
/// authenticate through a browser OAuth flow; GitHub uses a pasted personal
/// access token, because its token exists for the git CLI on the server host
/// (private repos) rather than for chat. The two flows have nothing else in
/// common, and merging them would imply a browser round-trip that a PAT does
/// not need.
///
/// The token is held only in the input signal while it is being submitted,
/// then cleared. Nothing here retains it.
pub struct GitHubSection {
    pub status: Option<GitHubAuthStatus>,
    /// True while a PAT is being validated or a disconnect is in flight.
    pub busy: bool,
    /// Whether the token input is showing.
    pub form_open: bool,
    /// Server-authored failure text, displayed verbatim.
    pub error: Option<String>,
    /// The typed token, read at submit time.
    pub token_input: Signal<String>,
    pub on_toggle_form: Rc<dyn Fn()>,
    pub on_submit: Rc<dyn Fn(String)>,
    pub on_disconnect: Rc<dyn Fn()>,
}

impl GitHubSection {
    pub fn view(&self) -> View {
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
            t("console.accent")
        } else {
            t("console.text_ghost")
        };

        let mut action = ghost_button(
            if busy {
                "Working..."
            } else if connected {
                "Disconnect"
            } else if form_open {
                "Cancel"
            } else {
                "Connect"
            },
            {
                let busy = busy;
                let connected = connected;
                let on_disconnect = self.on_disconnect.clone();
                let on_toggle_form = self.on_toggle_form.clone();
                move || {
                    if busy {
                        return;
                    }
                    if connected {
                        on_disconnect();
                    } else {
                        on_toggle_form();
                    }
                }
            },
        );
        if !busy {
            // No pointer and no hover while a request is in flight: a
            // live-looking button that ignores clicks reads as a dropped click.
            action = action.hover(|s| s.bg(t("console.overlay")));
        }
        if busy {
            action = action.opacity(0.5);
        }

        let mut section = column()
            .gap(16.)
            // Section heading, matching the "AI Providers" block above so the
            // two read as siblings rather than one being nested inside the
            // other.
            .child(page_header(
                "GitHub",
                "Lets this backend clone private repositories over HTTPS or SSH.",
            ))
            .child(
                column()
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
                            // Connected shows Disconnect; otherwise Connect
                            // toggles the token form. Never both.
                            .child(action),
                    ),
            );

        section = section.child(self.form_area());
        // Outside the form, errors still surface (e.g. a failed
        // disconnect) — otherwise the failure would be silent.
        if !form_open && let Some(error) = &self.error {
            section = section.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            );
        }

        section
    }

    /// Token input + submit button, shown only while the form is open.
    fn form_area(&self) -> View {
        if !(self.form_open && {
            let connected = self.status.as_ref().and_then(|s| s.connected) == Some(true);
            !connected
        }) {
            return div();
        }

        let mut body = column().gap(8.).child(
            text_input("Personal access token", self.token_input.clone())
                .w_full()
                .p(6.)
                .rounded(6.)
                .border(1.)
                .border_color(t("console.border"))
                .bg(t("console.canvas"))
                .text_size(12.)
                .text_color(t("console.text")),
        );

        body = body.child(accent_button("Connect", {
            let on_submit = self.on_submit.clone();
            let token_input = self.token_input.clone();
            move || {
                // Read the token out of the input at click time and hand
                // ownership to the caller, which drops it once the request
                // completes. Nothing here keeps a copy.
                on_submit(token_input.get());
            }
        }));

        if let Some(error) = &self.error {
            body = body.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            );
        }
        body
    }
}
