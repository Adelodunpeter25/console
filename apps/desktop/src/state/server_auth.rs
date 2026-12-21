//! Server device pairing for the desktop app.
//!
//! Separate from state/auth.rs, which is the *provider* OAuth flow (Codex /
//! Claude / Antigravity). Pairing authenticates this app to a Console
//! server: the server issues a device token only in exchange for a one-time
//! pairing grant, and the token is what every later request carries.
//!
//! The token itself never enters app state as a separate field: it goes
//! straight into the shared transport, and only its *presence* is reported,
//! so no widget can accidentally render it.

use super::ConsoleDesktopApp;
use console_core::services::{DeviceInfo, PairingData, PairingGrantRequest, ServerDevice};
use gpui::Context;

/// Pairing state for the Servers settings page. Its own entity, so a pairing
/// request repaints the settings page instead of the whole app.
#[derive(Default)]
pub struct ServerAuthSettings {
    /// The device this app is paired as on the active server. `None` means
    /// "not paired" — the server rejects every request in that state.
    pub device: Option<ServerDevice>,
    /// A short-lived pairing grant for another device (the QR flow).
    pub grant: Option<console_core::services::PairingGrantData>,
    /// True while a pairing or device request is in flight.
    pub busy: bool,
    /// Server-authored failure text for the pairing flows, shown verbatim.
    pub error: Option<String>,
}

impl ConsoleDesktopApp {
    /// Pair at startup from a harness-provided address and one-time grant.
    ///
    /// Hosted agents cannot drive the settings sheet, so the harness passes
    /// the same two values an operator would type through the environment.
    /// The token is persisted and installed on all client clones exactly as
    /// the interactive flow does, before any startup probe runs.
    pub fn pair_from_environment(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let window_handle = window.window_handle();
        let Ok(code) = std::env::var("CONSOLE_HARNESS_GRANT") else {
            return;
        };
        let host = std::env::var("CONSOLE_HARNESS_HOST")
            .or_else(|_| std::env::var("CONSOLE_BACKEND_URL"))
            .unwrap_or_default();
        if host.trim().is_empty() || code.trim().is_empty() {
            return;
        }
        let base_url = match console_shared::pairing::normalize_backend_url(&host) {
            Some(url) => url,
            None => return,
        };
        cx.spawn(async move |entity, cx| {
            let client = console_core::connections::shared()
                .upsert("harness-desktop-server", &base_url, None)
                .await;
            let result = client
                .server_auth
                .pair_with_code(&base_url, &code, "harness-desktop")
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| match result {
                        Ok((data, url)) => {
                            let device = data.device.clone();
                            this.apply_paired_device(url.clone(), &data, device, cx);
                            this.adopt_paired_server("Harness Server".to_string(), url.clone(), cx);
                            if let Some(env_id) = this
                                .environments
                                .iter()
                                .find(|env| {
                                    env.url.trim_end_matches('/') == url.trim_end_matches('/')
                                })
                                .map(|env| env.id.clone())
                            {
                                this.probe_environment(env_id, cx);
                            }
                            this.load_all_environment_sessions(cx);
                            this.sync_bus_streams(cx);
                            this.schedule_launch_route(window_handle, cx);
                        }
                        Err(error) => {
                            log::error!("Harness pairing failed: {error:#}");
                        }
                    });
                }
            });
        })
        .detach();
    }

    /// Jump to the screen named by `CONSOLE_HARNESS_ROUTE` once pairing lands.
    ///
    /// Runs after a short delay so the session and project lists have loaded;
    /// accepts chat:<id>, settings[:<tab>], files, terminal, changes,
    /// pullrequests, usage and snooze[:<session-id>] (the custom snooze
    /// calendar modal, for screenshots). Unknown values are ignored.
    fn schedule_launch_route(
        &mut self,
        window_handle: gpui::AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        let Ok(route) = std::env::var("CONSOLE_HARNESS_ROUTE") else {
            return;
        };
        let route = route.trim().to_string();
        if route.is_empty() {
            return;
        }
        cx.spawn(async move |entity, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(2500))
                .await;
            let _ = cx.update(|cx| {
                let _ = window_handle.update(cx, |_, window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| this.open_launch_route(&route, window, cx));
                    }
                });
            });
        })
        .detach();
    }

    fn open_launch_route(
        &mut self,
        route: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        use console_ui::settings::SettingsTab;
        let (name, arg) = match route.split_once(':') {
            Some((name, arg)) => (name, arg.trim()),
            None => (route, ""),
        };
        match name.to_ascii_lowercase().as_str() {
            "chat" if !arg.is_empty() => self.select_and_open_session(arg.to_string(), cx),
            "snooze" => {
                let session_id = if arg.is_empty() {
                    self.sessions_iter().next().map(|s| s.id.clone())
                } else {
                    Some(arg.to_string())
                };
                if let Some(session_id) = session_id {
                    self.open_snooze_custom(session_id, window, cx);
                }
            }
            "settings" => {
                let tab = match arg.to_ascii_lowercase().as_str() {
                    "providers" => SettingsTab::Providers,
                    "account" => SettingsTab::Account,
                    "usage" => SettingsTab::Usage,
                    "projects" => SettingsTab::Projects,
                    "models" => SettingsTab::Models,
                    "integrations" => SettingsTab::Integrations,
                    "mcp" => SettingsTab::Mcp,
                    "prompts" => SettingsTab::Prompts,
                    "keybindings" => SettingsTab::Keybindings,
                    "browser" => SettingsTab::Browser,
                    "updates" => SettingsTab::Updates,
                    _ => SettingsTab::Providers,
                };
                self.open_settings_tab(tab, window, cx);
            }
            "usage" => self.open_settings_tab(SettingsTab::Usage, window, cx),
            "pullrequests" => self.open_pull_requests(window, cx),
            "files" => self.open_file_tree_tab(cx),
            "terminal" => self.open_terminal_tab(window, cx),
            "changes" => self.open_changes_for_active_pane(cx),
            _ => log::warn!("Unknown harness route: {route}"),
        }
    }

    /// Pair this app with a server using a host and a pairing code.
    ///
    /// This is the flow the settings sheet drives: the operator copies a
    /// host and a short code off the server (or scans the QR code the
    /// server prints), and the desktop exchanges the code for a credential.
    pub fn pair_with_code(
        &mut self,
        host: String,
        code: String,
        device_name: String,
        cx: &mut Context<Self>,
    ) {
        let address = host.trim().trim_end_matches('/').to_string();
        let started = self.server_auth.update(cx, |auth, cx| {
            if address.is_empty() || code.trim().is_empty() {
                auth.error = Some("Enter the host and pairing code from the server.".to_string());
                cx.notify();
                return false;
            }
            auth.busy = true;
            auth.error = None;
            cx.notify();
            true
        });
        if !started {
            return;
        }

        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client
                .server_auth
                .pair_with_code(&address, &code, &device_name)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        match result {
                            Ok((data, base_url)) => {
                                let device = data.device.as_ref().cloned();
                                this.server_auth.update(cx, |auth, cx| {
                                    auth.busy = false;
                                    auth.error = None;
                                    auth.device = device.as_ref().map(|device| ServerDevice {
                                        id: device.id.clone(),
                                        name: device.name.clone(),
                                        platform: device.platform.clone(),
                                        created_at: None,
                                        last_seen_at: None,
                                        revoked_at: None,
                                    });
                                    cx.notify();
                                });
                                this.apply_paired_device(base_url.clone(), &data, device, cx);
                                let server_name = data
                                    .server
                                    .as_ref()
                                    .map(|server| server.name.clone())
                                    .filter(|name| !name.trim().is_empty())
                                    .unwrap_or_else(|| "Paired Server".to_string());
                                this.adopt_paired_server(server_name, base_url, cx);
                            }
                            Err(error) => {
                                this.server_auth.update(cx, |auth, cx| {
                                    auth.busy = false;
                                    auth.error = Some(error.to_string());
                                    cx.notify();
                                });
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Create a short-lived pairing grant for another device (the QR flow).
    ///
    /// The grant carries no reusable credential: it is single-use and short
    /// lived, so handing it to a phone is safe even if the phone is later
    /// lost. The desktop's own token is never included.
    ///
    /// The server cannot know the address the phone should use — it may be
    /// behind a proxy or a tunnel — so this app says which address it is
    /// reaching the server at, and the server builds the QR code from that.
    pub fn create_pairing_grant(&mut self, device_name: String, cx: &mut Context<Self>) {
        if device_name.trim().is_empty() {
            self.set_server_auth_error("Name the device you are pairing.".to_string(), cx);
            return;
        }
        let base_url = self.selected_server_url();
        // Only a paired device may mint a grant, so say so plainly instead
        // of letting the server answer "Authentication required." to a
        // question the user did not ask.
        if crate::persistence::server_auth_token(&base_url).is_none() {
            self.set_server_auth_error(
                "Pair this device with the server first: add the server with its host and pairing code."
                    .to_string(),
                cx,
            );
            return;
        }
        self.server_auth.update(cx, |auth, cx| {
            auth.busy = true;
            auth.error = None;
            cx.notify();
        });

        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client
                .server_auth
                .create_pairing_grant(PairingGrantRequest {
                    device_name: device_name.clone(),
                    platform: "desktop".to_string(),
                    base_url: base_url.clone(),
                })
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.server_auth.update(cx, |auth, cx| {
                            auth.busy = false;
                            match result {
                                Ok(grant) => {
                                    auth.error = None;
                                    auth.grant = Some(grant);
                                }
                                Err(error) => auth.error = Some(error.to_string()),
                            }
                            cx.notify();
                        });
                    });
                }
            });
        })
        .detach();
    }

    /// Install a freshly issued device token: persist it for that server and
    /// put it on the shared transport.
    fn apply_paired_device(
        &mut self,
        server_url: String,
        data: &PairingData,
        device: Option<DeviceInfo>,
        cx: &mut Context<Self>,
    ) {
        let _ = crate::persistence::save_server_auth(
            &server_url,
            crate::persistence::StoredServerAuth {
                token: data.token.clone(),
                device_id: device.as_ref().map(|d| d.id.clone()).unwrap_or_default(),
                device_name: device.as_ref().map(|d| d.name.clone()).unwrap_or_default(),
                expires_at: data.expires_at,
            },
        );
        let client = self.client_for_selected_server();
        let token = data.token.clone();
        cx.spawn(async move |_entity, _cx| {
            client.set_auth_token(Some(token)).await;
        })
        .detach();
    }

    /// Point the app at the server it just paired with.
    ///
    /// A pairing URL names its server, so pairing with one means "connect to
    /// this machine" — the environment the app was on before may be a
    /// different one, and a device token is only valid on the server that
    /// issued it. An environment for that address is reused if it already
    /// exists, so pairing twice does not litter the list.
    fn adopt_paired_server(&mut self, name: String, url: String, cx: &mut Context<Self>) {
        let existing = self
            .environments
            .iter()
            .find(|env| env.url.trim_end_matches('/') == url.trim_end_matches('/'))
            .map(|env| env.id.clone());
        let env_id = match existing {
            Some(id) => {
                // The server names itself, and a paired environment is
                // named after the server it talks to. Without this the
                // name stays whatever placeholder the user typed before
                // the server had a chance to answer.
                self.update_environment(id.clone(), name, url, cx);
                id
            }
            None => {
                self.add_environment(name, url, cx);
                match self.environments.last() {
                    Some(env) => env.id.clone(),
                    None => return,
                }
            }
        };
        // Settings now shows the server that was just paired.
        self.select_settings_server(env_id, cx);
    }

    /// Drop the device credential from the transport and from disk.
    pub fn unpair_server(&mut self, cx: &mut Context<Self>) {
        let url = self.selected_server_url();
        let _ = crate::persistence::clear_server_auth(&url);
        self.server_auth.update(cx, |auth, cx| {
            auth.device = None;
            auth.grant = None;
            cx.notify();
        });
        self.clear_paired_device(cx);
        cx.notify();
    }

    /// Drop a spent pairing grant, so a fresh one is never shown beside it.
    pub(crate) fn clear_pairing_grant(&mut self, cx: &mut Context<Self>) {
        self.server_auth.update(cx, |auth, cx| {
            auth.grant = None;
            cx.notify();
        });
    }

    fn set_server_auth_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.server_auth.update(cx, |auth, cx| {
            auth.error = Some(error);
            cx.notify();
        });
    }

    fn clear_paired_device(&mut self, cx: &mut Context<Self>) {
        let client = self.client_for_selected_server();
        cx.spawn(async move |_entity, _cx| {
            client.set_auth_token(None).await;
        })
        .detach();
    }
}
