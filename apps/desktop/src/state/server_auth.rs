//! Harness-only server pairing: exchanges a one-time grant from the
//! environment for a device token at startup. Users sign in with an account
//! instead (state/account.rs).

use super::ConsoleDesktopApp;
use console_core::services::{DeviceInfo, PairingData};
use gpui::Context;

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
                    "experimental" => SettingsTab::Experimental,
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

    /// Install a freshly issued device token: persist it for that server and
    /// put it on the shared transport.
    fn apply_paired_device(
        &mut self,
        server_url: String,
        data: &PairingData,
        device: Option<DeviceInfo>,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = crate::persistence::save_server_auth(
            &server_url,
            crate::persistence::StoredServerAuth {
                token: data.token.clone(),
                device_id: device.as_ref().map(|d| d.id.clone()).unwrap_or_default(),
                device_name: device.as_ref().map(|d| d.name.clone()).unwrap_or_default(),
                expires_at: data.expires_at,
            },
        ) {
            log::warn!("Could not save the paired server's token: {error}");
        }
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
}
