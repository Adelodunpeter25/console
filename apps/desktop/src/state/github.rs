//! GitHub git-credential state for the Providers settings page.
//!
//! Separate from state/auth.rs, which is the OAuth flow for the LLM chat
//! providers (Codex / Claude / Antigravity). GitHub is not a chat provider —
//! its token exists so the git CLI on the *server host* can clone private
//! repositories — so it authenticates by pasted token, not by browser.
//!
//! That difference is why this cannot reuse `login_provider`: that path opens
//! a browser and waits on a loopback listener bound to this machine, which
//! never completes when the backend is a remote box.

use super::ConsoleDesktopApp;
use gpui::Context;

/// The Providers page's GitHub row. Its own entity, so a status fetch or a busy
/// flip repaints the settings page instead of the whole app.
#[derive(Default)]
pub struct GithubSettings {
    pub status: Option<console_core::types::GitHubAuthStatus>,
    /// True while a PAT is being validated or removed, so the row can disable
    /// its buttons rather than firing duplicate requests.
    pub busy: bool,
    /// Whether the token input is showing. Hidden once connected.
    pub form_open: bool,
    /// Server-authored failure text, shown verbatim. Cleared on any new action.
    pub error: Option<String>,
}

impl ConsoleDesktopApp {
    /// Ask the server for the stored GitHub credential state.
    ///
    /// A failure is reported, not silent: "Not connected" must mean "no
    /// token", and a failed fetch showing the same text made an unreachable
    /// backend indistinguishable from a disconnected account. The error
    /// renders under the row, where a form error would also appear.
    pub fn refresh_github_status(&mut self, cx: &mut Context<Self>) {
        let client = self.client_for_selected_server();
        let server = self.settings_server_id();
        cx.spawn(async move |entity, cx| {
            let result = client.auth.github_status().await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if !this.settings_still_shows(&server) {
                            return;
                        }
                        this.github.update(cx, |github, cx| {
                            match result {
                                Ok(status) => {
                                    github.status = Some(status);
                                    github.error = None;
                                }
                                Err(error) => github.error = Some(error.to_string()),
                            }
                            cx.notify();
                        });
                    });
                }
            });
        })
        .detach();
    }

    /// Validate and store a personal access token.
    ///
    /// The token is written straight into the request body and never retained
    /// in app state — the caller drops it as soon as this returns. On success
    /// the cached username/scopes replace the typed token, so the UI can clear
    /// the field without losing the row's state.
    pub fn connect_github(&mut self, token: String, cx: &mut Context<Self>) {
        let trimmed = token.trim().to_string();
        let started = self.github.update(cx, |github, cx| {
            if trimmed.is_empty() {
                github.error = Some("Enter a personal access token.".to_string());
                cx.notify();
                return false;
            }
            if github.busy {
                return false;
            }
            github.busy = true;
            github.error = None;
            cx.notify();
            true
        });
        if !started {
            return;
        }

        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client.auth.connect_github(&trimmed).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.github.update(cx, |github, cx| {
                            match result {
                                Ok(status) => {
                                    github.status = Some(status);
                                    github.error = None;
                                }
                                // The server's wording is already written to be
                                // shown as-is (it separates "bad token" from
                                // "GitHub is down"), so pass it through rather than
                                // rewriting it.
                                Err(error) => github.error = Some(error.to_string()),
                            }
                            github.busy = false;
                            cx.notify();
                        });
                    });
                }
            });
        })
        .detach();
    }

    /// Remove the stored token. Safe to call when already disconnected.
    pub fn disconnect_github(&mut self, cx: &mut Context<Self>) {
        let started = self.github.update(cx, |github, cx| {
            if github.busy {
                return false;
            }
            github.busy = true;
            github.error = None;
            cx.notify();
            true
        });
        if !started {
            return;
        }

        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client.auth.disconnect_github().await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.github.update(cx, |github, cx| {
                            github.busy = false;
                            // Drop the cached status either way: if the remove call
                            // failed but the token is gone, a stale "connected" row
                            // would be worse than showing disconnected.
                            github.status = None;
                            if let Err(error) = result {
                                github.error = Some(error.to_string());
                            }
                            cx.notify();
                        });
                    });
                }
            });
        })
        .detach();
    }

    /// Show or hide the token field.
    pub fn set_github_form_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.github.update(cx, |github, cx| {
            github.form_open = open;
            // Closing the sheet must not leave the previous failure on screen.
            if !open {
                github.error = None;
            }
            cx.notify();
        });
    }

    /// The cached status is stale (server changed, or a call proved the token
    /// is gone); the repo-task paths and the server switch drop it.
    pub(crate) fn clear_github_status(&mut self, cx: &mut Context<Self>) {
        self.github.update(cx, |github, cx| {
            github.status = None;
            cx.notify();
        });
    }
}
