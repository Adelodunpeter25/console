use super::ConsoleDesktopApp;
use crate::persistence::store::{
    PersistedEnvironment, PersistedEnvironmentsState, save_environment_list_preserving_active,
    save_environments,
};
use console_ui::settings::{EnvironmentRow, ProbeState};
use gpui::Context;
use serde::{Deserialize, Serialize};
use futures::future::Either;
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Environment {
    pub id: String,
    pub name: String,
    pub url: String,
}

/// The client bound to one server, independent of which server is active.
/// Built once per server by the shared manager, so a request for one server can
/// never land on another. Registers the server on first use.
pub(crate) async fn client_for_env(env_id: &str, url: &str) -> console_core::ConsoleClient {
    console_core::connections::shared()
        .upsert(env_id, url, crate::persistence::server_auth_token(url))
        .await
}

/// What the settings pages show for a server's status. A server that answers
/// 401 is reachable: it just has not paired this device.
fn probe_state_for(status: console_core::ServerStatus) -> ProbeState {
    match status {
        console_core::ServerStatus::Unknown => ProbeState::Unknown,
        console_core::ServerStatus::Probing => ProbeState::Probing,
        console_core::ServerStatus::Online | console_core::ServerStatus::Unauthorized => {
            ProbeState::Ok
        }
        console_core::ServerStatus::Offline => ProbeState::Failed,
    }
}

impl Environment {
    /// The server seeded on first launch.
    ///
    /// Windows is a thin client with no local server to assume, so a first
    /// run starts with no environment and lands on the add-server form.
    /// `CONSOLE_BACKEND_URL` still seeds one for development.
    pub fn default_local() -> Option<Self> {
        let configured = std::env::var("CONSOLE_BACKEND_URL").ok();

        #[cfg(target_os = "windows")]
        let url = configured?;

        #[cfg(not(target_os = "windows"))]
        let url = configured.unwrap_or_else(|| "http://localhost:3000".to_string());

        Some(Self {
            id: "default-local".to_string(),
            name: "Local Server".to_string(),
            url,
        })
    }
}

impl ConsoleDesktopApp {
    pub fn init_environments(
        &mut self,
        persisted: Option<PersistedEnvironmentsState>,
        inherited_environment_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let def = Environment::default_local();
        // Only write back when something actually changed: this runs on every
        // launch and a save is a full store read + rewrite.
        let mut mutated = false;
        if let Some(state) = persisted
            && !state.environments.is_empty()
        {
            let mut fixed_legacy_url = false;
            self.environments = state
                .environments
                .into_iter()
                .map(|e| {
                    // Fix legacy mock 4040 port or placeholder from initial test to true default local url
                    let url = match e.url.as_str() {
                        "http://127.0.0.1:4040" | "http://localhost:4040" => match &def {
                            Some(def) => {
                                fixed_legacy_url = true;
                                def.url.clone()
                            }
                            None => e.url,
                        },
                        _ => e.url,
                    };
                    Environment {
                        id: e.id,
                        name: e.name,
                        url,
                    }
                })
                .collect();
            let persisted_active_id = state.active_id;
            self.active_env_id = inherited_environment_id
                .filter(|id| self.environments.iter().any(|e| &e.id == id))
                .or_else(|| {
                    persisted_active_id.filter(|id| self.environments.iter().any(|e| &e.id == id))
                })
                .or_else(|| self.environments.first().map(|e| e.id.clone()));
            mutated = fixed_legacy_url;
        }
        if self.environments.is_empty() {
            if let Some(def) = def {
                self.active_env_id = Some(def.id.clone());
                self.environments = vec![def];
                mutated = true;
            }
        } else if self.active_env_id.is_none() {
            self.active_env_id = self.environments.first().map(|e| e.id.clone());
        }
        if mutated {
            self.save_persisted_environments();
        }

        // Boot into an un-onboarded server is the case this panel exists for:
        // the user just opened the app onto a machine they have not set up.
        // `active_env_id` is assigned directly here rather than through
        // `activate_environment`, so this has to be checked explicitly or the
        // launch case would never fire.
        self.maybe_show_onboarding(self.active_env_id.clone().as_deref(), cx);

        let active_url = self.active_environment_url();

        // The device this app is known as on the server, restored beside the
        // token. The server never sends it back, so it is read from the
        // credential store; without it the app cannot tell which entry on
        // the server's device list is this one, and would offer to revoke
        // itself.
        if let Some(auth) = crate::persistence::load_server_auth(&active_url)
            && !auth.device_id.is_empty()
        {
            self.server_device = Some(console_core::services::ServerDevice {
                id: auth.device_id,
                name: auth.device_name,
                platform: "desktop".to_string(),
                created_at: None,
                last_seen_at: None,
                revoked_at: None,
            });
        }

        if let Some(active_id) = self.active_env_id.clone() {
            cx.spawn(async move |entity, cx| {
                let client = client_for_env(&active_id, &active_url).await;
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            if this.is_env_active(&active_id) {
                                this.set_active_client(client, cx);
                                this.restart_active_server_work(cx);
                                this.sync_browser_cookies_to_server(cx);
                            }
                        });
                    }
                });
            })
            .detach();
        }

        // Auto probe configured environments and load their session lists
        let env_ids: Vec<String> = self.environments.iter().map(|e| e.id.clone()).collect();
        for id in env_ids {
            self.probe_environment(id, cx);
        }
        self.load_all_environment_sessions(cx);
    }

    pub fn active_environment_url(&self) -> String {
        self.active_env_id
            .as_ref()
            .and_then(|id| self.environments.iter().find(|e| &e.id == id))
            .map(|e| e.url.clone())
            .or_else(|| Environment::default_local().map(|e| e.url))
            .unwrap_or_default()
    }

    pub fn save_persisted_environments(&self) {
        let environments: Vec<PersistedEnvironment> = self
            .environments
            .iter()
            .map(|e| PersistedEnvironment {
                id: e.id.clone(),
                name: e.name.clone(),
                url: e.url.clone(),
            })
            .collect();
        if self.is_main_window {
            // Only the main window owns the boot server (`active_id`).
            save_environments(PersistedEnvironmentsState {
                environments,
                active_id: self.active_env_id.clone(),
            });
        } else {
            // Secondary "New Window" instances share the server list but must
            // never overwrite which server the main window boots with.
            save_environment_list_preserving_active(environments);
        }
    }

    pub fn environment_rows(&self) -> Vec<EnvironmentRow> {
        self.environments
            .iter()
            .map(|e| {
                let is_active = self.active_env_id.as_deref() == Some(&e.id);
                let probe_state = self
                    .env_probes
                    .get(&e.id)
                    .copied()
                    .unwrap_or(ProbeState::Unknown);
                EnvironmentRow {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    url: e.url.clone(),
                    is_active,
                    probe_state,
                }
            })
            .collect()
    }

    pub fn probe_environment(&mut self, env_id: String, cx: &mut Context<Self>) {
        let Some(env) = self.environments.iter().find(|e| e.id == env_id) else {
            return;
        };
        let url = env.url.clone();
        self.env_probes.insert(env_id.clone(), ProbeState::Probing);
        cx.notify();

        cx.spawn(async move |entity, cx| {
            client_for_env(&env_id, &url).await;
            let status = console_core::connections::shared()
                .probe(&env_id, Duration::from_secs(6))
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.env_probes.insert(env_id, probe_state_for(status));
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Bring the settings-facing probe state in line with what the manager
    /// learned from real requests, not only from probes.
    pub(crate) fn sync_probe_state(&mut self, env_id: &str) {
        let status = console_core::connections::shared().status(env_id);
        if status != console_core::ServerStatus::Unknown {
            self.env_probes
                .insert(env_id.to_string(), probe_state_for(status));
        }
    }

    pub fn add_environment(&mut self, name: String, url: String, cx: &mut Context<Self>) {
        let id = format!(
            "env-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
        );
        let env = Environment { id, name, url };
        let env_id = env.id.clone();
        self.environments.push(env);
        self.save_persisted_environments();
        self.probe_environment(env_id, cx);
        self.load_all_environment_sessions(cx);
        self.sync_notification_streams(cx);
        crate::window::broadcast_settings_refresh(cx);
        cx.notify();
    }

    pub fn update_environment(
        &mut self,
        env_id: String,
        name: String,
        url: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(env) = self.environments.iter_mut().find(|e| e.id == env_id) {
            env.name = name;
            let url_changed = env.url != url;
            env.url = url.clone();
            self.save_persisted_environments();

            if self.active_env_id.as_deref() == Some(&env_id) && url_changed {
                self.port_stream = None;
                self.forwarded_ports_by_project.clear();
                let client = self.client.clone();
                cx.spawn(async move |entity, cx| {
                    client.local_forwards.clear().await;
                    client.set_base_url(&url).await;
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.load_sessions(cx);
                                this.load_providers(cx);
                                this.load_projects(cx);
                                this.refresh_auth_status(cx);
                                this.stt_status = None;
                                this.refresh_stt_status(cx);
                                // The URL changed: the repo list belongs to
                                // the old server until refetched.
                                this.github_repos = None;
                                this.github_repos_loaded = false;
                                this.fetch_usage(cx);
                                this.init_port_stream(cx);
                                this.sync_browser_cookies_to_server(cx);
                                cx.notify();
                            });
                        }
                    });
                })
                .detach();
            }

            self.probe_environment(env_id, cx);
            self.load_all_environment_sessions(cx);
            self.sync_notification_streams(cx);
            crate::window::broadcast_settings_refresh(cx);
            cx.notify();
        }
    }

    pub fn remove_environment(&mut self, env_id: String, cx: &mut Context<Self>) {
        if self.active_env_id.as_deref() == Some(&env_id) {
            return; // Cannot remove active
        }
        self.environments.retain(|e| e.id != env_id);
        self.env_probes.remove(&env_id);
        console_core::connections::shared().remove(&env_id);
        self.sessions_by_env.remove(&env_id);
        self.projects_by_env.remove(&env_id);
        self.session_env_hint.retain(|_, hinted| hinted != &env_id);
        self.session_layouts_cache.retain(|(env, _), _| env != &env_id);
        self.sync_notification_streams(cx);
        if self.sidebar_env_filter.as_deref() == Some(&env_id) {
            self.sidebar_env_filter = None;
        }
        self.save_persisted_environments();
        crate::window::broadcast_settings_refresh(cx);
        cx.notify();
    }

    pub(crate) fn set_active_client(
        &mut self,
        client: console_core::ConsoleClient,
        cx: &mut Context<Self>,
    ) {
        self.client = client.clone();
        console_ui::chat::set_workspace_image_client(&client);
        console_ui::chat::set_html_render_client(&client);
        self.quick_open_palette
            .update(cx, |p, _| p.set_client(client.clone()));
        self.global_search_panel
            .update(cx, |p, _| p.set_client(client.clone()));
        self.project_browse_palette
            .update(cx, |p, _| p.set_client(client.clone()));
        if let Some(ref computer) = self.computer_view {
            computer.update(cx, |view, _| view.set_client(client.clone()));
        }
        if let Some(ref device) = self.device_view {
            device.update(cx, |view, _| view.set_client(client));
        }
    }

    /// The active server's id and address, read when asked rather than held.
    pub(crate) fn active_env(&self) -> Option<(String, String)> {
        let id = self.active_env_id.clone()?;
        let url = self.env_url(&id)?;
        Some((id, url))
    }

    /// Streams and loads that must talk to whichever server is active now.
    /// Run after the active client changes, and once at startup when it is set.
    pub(crate) fn restart_active_server_work(&mut self, cx: &mut Context<Self>) {
        self.init_port_stream(cx);
        self.init_automation_stream(cx);
        self.init_webhook_stream(cx);
        self.refresh_draft_session_ids(cx);
        self.refresh_auth_status(cx);
        self.refresh_stt_status(cx);
    }

    pub(crate) fn env_url(&self, env_id: &str) -> Option<String> {
        self.environments
            .iter()
            .find(|e| e.id == env_id)
            .map(|e| e.url.clone())
    }

    pub(crate) fn is_env_active(&self, env_id: &str) -> bool {
        self.active_env_id.as_deref() == Some(env_id)
    }

    pub fn load_all_environment_sessions(&mut self, cx: &mut Context<Self>) {
        for env in self.environments.clone() {
            self.load_environment_sessions(env.id, cx);
        }
    }

    /// Every server except the active one, whose list is already live.
    pub fn load_inactive_environment_sessions(&mut self, cx: &mut Context<Self>) {
        for env in self.environments.clone() {
            if !self.is_env_active(&env.id) {
                self.load_environment_sessions(env.id, cx);
            }
        }
    }

    pub fn load_environment_sessions(&mut self, env_id: String, cx: &mut Context<Self>) {
        let Some(url) = self.env_url(&env_id) else {
            return;
        };
        cx.spawn(async move |entity, cx| {
            let client = client_for_env(&env_id, &url).await;
            let connections = console_core::connections::shared();
            // The pool only bounds connecting; a server that accepts and then
            // stalls would otherwise leave this request pending forever.
            let fetch = Box::pin(async {
                futures::join!(client.sessions.list(None, None), client.projects.list())
            });
            let timeout = Box::pin(cx.background_executor().timer(Duration::from_secs(10)));
            let Either::Left((fetched, _)) = futures::future::select(fetch, timeout).await else {
                log::warn!("Timed out loading sessions from environment {env_id}");
                connections.set_status(&env_id, console_core::ServerStatus::Offline);
                return;
            };
            let (sessions_res, projects_res) = fetched;
            match &sessions_res {
                Ok(_) => connections.set_status(&env_id, console_core::ServerStatus::Online),
                Err(err) => {
                    log::warn!("Failed to load sessions from environment {env_id}: {err:#}");
                    connections.note_failure(&env_id, err);
                }
            }
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        // Removed or re-pointed while the request was in flight.
                        if this.env_url(&env_id).as_deref() != Some(url.as_str()) {
                            return;
                        }
                        this.sync_probe_state(&env_id);
                        if let Ok(sessions) = sessions_res {
                            this.sessions_by_env
                                .insert(env_id.clone(), std::rc::Rc::from(sessions));
                            this.refresh_dock_badge();
                        }
                        if let Ok(projects) = projects_res {
                            this.projects_by_env
                                .insert(env_id.clone(), std::rc::Rc::from(projects));
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Drop everything remembered about a chat that no longer exists.
    pub(crate) fn forget_session_caches(&mut self, env_id: &str, session_id: &str) {
        self.session_layouts_cache
            .remove(&(env_id.to_string(), session_id.to_string()));
        self.session_env_hint.remove(session_id);
    }

    pub fn env_id_for_session(&self, session_id: &str) -> Option<String> {
        for (env_id, sessions) in &self.sessions_by_env {
            if sessions.iter().any(|s| s.id == session_id) {
                return Some(env_id.clone());
            }
        }
        self.session_env_hint
            .get(session_id)
            .filter(|env_id| self.environments.iter().any(|e| &&e.id == env_id))
            .cloned()
    }

    /// Open a chat from any server. Nothing is switched, parked or reloaded: the
    /// chat's server comes from the chat, and its desk opens as for any chat.
    pub fn open_session_across_environments(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        self.select_and_open_session(session_id, cx);
    }

    pub fn merged_sidebar_data(
        &self,
    ) -> (
        std::rc::Rc<[console_core::SessionHeader]>,
        std::rc::Rc<[console_core::ProjectInfo]>,
        std::collections::HashMap<String, console_ui::layout::sidebar::SessionRowMeta>,
    ) {
        let empty: std::rc::Rc<[console_core::SessionHeader]> = std::rc::Rc::from([]);
        let empty_projects: std::rc::Rc<[console_core::ProjectInfo]> = std::rc::Rc::from([]);
        let lists: Vec<console_core::ServerLists> = self
            .environments
            .iter()
            .map(|env| console_core::ServerLists {
                id: &env.id,
                name: &env.name,
                sessions: self.sessions_by_env.get(&env.id).unwrap_or(&empty),
                projects: self.projects_by_env.get(&env.id).unwrap_or(&empty_projects),
            })
            .collect();
        let merged = console_core::merge_server_lists(&lists, self.sidebar_env_filter.as_deref());
        let meta = merged
            .sessions
            .iter()
            .map(|s| {
                (
                    s.id.clone(),
                    console_ui::layout::sidebar::SessionRowMeta {
                        host: merged.host_by_session.get(&s.id).cloned(),
                    },
                )
            })
            .collect();
        (
            std::rc::Rc::from(merged.sessions),
            std::rc::Rc::from(merged.projects),
            meta,
        )
    }
}
