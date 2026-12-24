//! Pasted provider API keys for the Providers settings page.
//!
//! Separate from state/auth.rs, which is the OAuth flow for the LLM chat
//! providers (Codex / Claude / Antigravity). A key provider authenticates by a
//! secret the user types once and nobody renews, so — like GitHub's token — it
//! cannot reuse `login_provider`.
//!
//! The key never lands in app state. It goes from the text input into the
//! request body and is dropped when the request completes; what is cached is
//! only *whether* one exists, which is all the server will tell us anyway.

use super::ConsoleDesktopApp;
use gpui::Context;

/// Pasted-key state for the Providers page. Its own entity, so a key write
/// repaints the settings page instead of the whole app.
#[derive(Default)]
pub struct ProviderCredentialSettings {
    /// Whether each provider has a key and where it came from — never the key,
    /// which lives on the server and is not readable through any endpoint.
    pub statuses: std::collections::HashMap<String, console_core::types::ProviderCredentialStatus>,
    /// Provider ids with a key write or removal in flight, so a row can
    /// disable its buttons rather than firing duplicate requests.
    pub busy: std::collections::HashSet<String>,
    /// Provider ids whose key field is currently showing.
    pub forms_open: std::collections::HashSet<String>,
    /// Server-authored failure text for the key fields, shown verbatim.
    pub error: Option<String>,
}

impl ConsoleDesktopApp {
    /// Ask the server which providers have a key stored.
    ///
    /// Reported, not silent, for GitHub's reason: "Using the free tier" must
    /// mean "no key", and a failed fetch rendering the same text made an
    /// unreachable backend indistinguishable from an unconfigured provider.
    pub fn refresh_provider_credentials(&mut self, cx: &mut Context<Self>) {
        let client = self.client_for_selected_server();
        let server = self.settings_server_id();
        cx.spawn(async move |entity, cx| {
            let result = client.auth.provider_credentials().await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if !this.settings_still_shows(&server) {
                            return;
                        }
                        this.provider_credentials.update(cx, |creds, cx| {
                            match result {
                                Ok(statuses) => {
                                    creds.statuses = statuses.providers;
                                    creds.error = None;
                                }
                                Err(error) => creds.error = Some(error.to_string()),
                            }
                            cx.notify();
                        });
                    });
                }
            });
        })
        .detach();
    }

    /// Store a pasted API key on the server for one provider.
    ///
    /// The key goes into the request body and is never retained — the caller
    /// drops it as soon as this returns. On success the server's status for
    /// that provider replaces whatever was cached, so the row updates without
    /// a second round trip.
    pub fn set_provider_credential(
        &mut self,
        provider: String,
        api_key: String,
        cx: &mut Context<Self>,
    ) {
        let trimmed = api_key.trim().to_string();
        let started = self.provider_credentials.update(cx, |creds, cx| {
            if trimmed.is_empty() {
                creds.error = Some("Enter an API key.".to_string());
                cx.notify();
                return false;
            }
            if creds.busy.contains(&provider) {
                return false;
            }
            creds.busy.insert(provider.clone());
            creds.error = None;
            cx.notify();
            true
        });
        if !started {
            return;
        }

        let client = self.client_for_selected_server();
        let server = self.settings_server_id();
        cx.spawn(async move |entity, cx| {
            let result = client
                .auth
                .set_provider_credential(&provider, &trimmed)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.provider_credentials.update(cx, |creds, cx| {
                            match result {
                                Ok(response) => {
                                    creds.statuses.insert(
                                        provider.clone(),
                                        console_core::types::ProviderCredentialStatus {
                                            configured: response.configured,
                                            source: response.source,
                                            updated_at: None,
                                        },
                                    );
                                    creds.error = None;
                                }
                                // The server's wording is written to be shown as-is.
                                Err(error) => creds.error = Some(error.to_string()),
                            }
                            creds.busy.remove(&provider);
                            cx.notify();
                        });
                        this.invalidate_provider_models(server.as_deref(), &provider, cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Remove a provider's stored key, falling back to its free tier.
    ///
    /// Cannot remove a key supplied by the server's environment variable, so
    /// the UI hides the action rather than offering one that does nothing.
    pub fn clear_provider_credential(&mut self, provider: String, cx: &mut Context<Self>) {
        let started = self.provider_credentials.update(cx, |creds, cx| {
            if creds.busy.contains(&provider) {
                return false;
            }
            creds.busy.insert(provider.clone());
            creds.error = None;
            cx.notify();
            true
        });
        if !started {
            return;
        }

        let client = self.client_for_selected_server();
        let server = self.settings_server_id();
        cx.spawn(async move |entity, cx| {
            let result = client.auth.clear_provider_credential(&provider).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.provider_credentials.update(cx, |creds, cx| {
                            // Drop the cached status either way: if the call failed
                            // but the key is gone, a stale "Using your API key" row
                            // would be worse than showing the free tier.
                            creds.statuses.insert(
                                provider.clone(),
                                console_core::types::ProviderCredentialStatus {
                                    configured: None,
                                    source: None,
                                    updated_at: None,
                                },
                            );
                            if let Err(error) = result {
                                creds.error = Some(error.to_string());
                            }
                            creds.busy.remove(&provider);
                            cx.notify();
                        });
                        this.invalidate_provider_models(server.as_deref(), &provider, cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Show or hide one provider's key field.
    pub fn set_provider_credential_form_open(
        &mut self,
        provider: String,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        self.provider_credentials.update(cx, |creds, cx| {
            if open {
                creds.forms_open.insert(provider);
            } else {
                creds.forms_open.remove(&provider);
                // Closing the form must not leave a previous failure on screen.
                creds.error = None;
            }
            cx.notify();
        });
    }
}
