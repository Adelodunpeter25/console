use super::ConsoleDesktopApp;
use crate::persistence::store::{
    PersistedEnvironment, PersistedEnvironmentsState, save_environment_list_preserving_active,
    save_environments,
};
use console_core::ModelFavorite;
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

/// What a sidebar row can do to a chat that lives on a server other than the
/// active one.
pub(crate) enum RemoteSessionAction {
    TogglePin,
    Settle(bool),
    ToggleRead,
    Delete,
    Rename(String),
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

fn worktree_branch(session: &console_core::SessionHeader) -> Option<&str> {
    session
        .worktree
        .as_ref()
        .map(|wt| wt.branch.as_str())
        .filter(|b| !b.is_empty())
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

        let client = self.client.clone();
        cx.spawn(async move |entity, cx| {
            client.set_base_url(&active_url).await;
            // Restore this server's paired device token, if there is one. The
            // token is per-server, so a fresh environment starts unpaired
            // rather than inheriting the previous server's credential.
            client
                .set_auth_token(crate::persistence::server_auth_token(&active_url))
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.init_port_stream(cx);
                        this.sync_browser_cookies_to_server(cx);
                    });
                }
            });
        })
        .detach();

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

    pub fn activate_environment(&mut self, env_id: String, cx: &mut Context<Self>) {
        if self.active_env_id.as_deref() == Some(&env_id) {
            return;
        }
        let Some(env) = self.environments.iter().find(|e| e.id == env_id).cloned() else {
            return;
        };
        self.save_current_session_layout(cx);
        self.active_env_id = Some(env_id);
        // Switching servers is the other half of the trigger. Each server keeps
        // its own dismissal bit, so a server already set up stays silent while
        // a newly added one opens the panel.
        self.maybe_show_onboarding(self.active_env_id.clone().as_deref(), cx);
        // Drop the old backend's stream and localhost listeners before
        // switching its shared transport.
        self.port_stream = None;
        let old_client = self.client.clone();
        cx.spawn(async move |_, _| {
            old_client.local_forwards.clear().await;
        })
        .detach();
        // Persist immediately (main window writes `active_id`; secondaries
        // preserve it) so a restart boots this server instead of the stale
        // one from the previous `state.json`.
        self.save_persisted_environments();
        crate::window::broadcast_settings_refresh(cx);
        cx.notify();

        let client = self.client.clone();
        let url = env.url;

        cx.spawn(async move |entity, cx| {
            client.set_base_url(&url).await;
            client
                .set_auth_token(crate::persistence::server_auth_token(&url))
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        // Reset in-memory session and workspace caches, closing all open tabs
                        this.sessions = std::rc::Rc::from([]);
                        this.selected_session_id = None;
                        this.projects = std::rc::Rc::from([]);
                        this.selected_project_id = None;
                        // The GitHub repo list belongs to the old server; the
                        // next menu open refetches it from the new one.
                        this.github_repos = None;
                        this.github_repos_loaded = false;
                        this.branches = std::rc::Rc::from([]);
                        this.branch_loaded = false;
                        this.transcript_scroll_positions.clear();
                        this.clear_transcript_pagination();

                        // Close all tabs and collapse splits back to clean main pane
                        this.workspace_root = console_core::WorkspaceNode::leaf("pane-main");
                        this.project_workspace_roots.clear();
                        this.active_pane_id = Some("pane-main".to_string());
                        this.workspace_pane_states.clear();
                        this.terminals.clear();
                        this.attachments.clear();
                        this.browser_annotations.clear();
                        this.history_draft_attachments.clear();
                        this.history_draft_annotations.clear();
                        this.todo_items.clear();
                        this.queued_prompts.clear();
                        this.running_sessions.clear();
                        this.wake_records.clear();
                        this.wake_boundary_pushed_at.clear();
                        this.stream_render_pending.clear();
                        this.transcript_view
                            .update(cx, |t, cx| t.set_turns(Vec::new(), cx));
                        this.composer_input.update(cx, |input, cx| input.clear(cx));

                        this.usage_reports = None;
                        this.usage_loading = false;
                        this.usage_last_fetched = None;

                        // Server-scoped caches the old backend owned. Favourites
                        // are per server, so they clear here and refetch below;
                        // the rest are refetched lazily on their next surface
                        // open, but must not survive the switch.
                        this.favorites = std::rc::Rc::new(std::collections::HashSet::new());
                        this.models_by_provider =
                            std::rc::Rc::new(std::collections::HashMap::new());
                        this.loading_models.clear();
                        this.provider_credentials.clear();
                        this.provider_credential_error = None;
                        this.github_status = None;
                        this.github_error = None;
                        this.integrations = Vec::new();
                        this.integrations_error = None;
                        this.forwarded_ports_by_project.clear();
                        this.project_scripts_by_project.clear();
                        this.active_project_shortcuts.clear();
                        // Dropping the map drops the stream tasks, which stop
                        // their SSE loops when the entities go away.
                        this.project_script_streams.clear();
                        this.right_sidebar_terminals_by_cwd.clear();

                        // Session-keyed run state from the old server: the
                        // sessions are gone, so keeping these only risks a
                        // stale id colliding with a new one.
                        this.pending_questions.clear();
                        this.question_selected.clear();
                        this.agent_notices.clear();
                        this.session_errors.clear();
                        this.session_run_tokens.clear();
                        this.pagination_in_flight.clear();
                        this.session_subagents.clear();
                        this.session_background_work.clear();

                        // Old server's file and review payloads must never be
                        // shown as the new server's.
                        this.open_file_contents.clear();
                        this.open_file_errors.clear();
                        this.open_image_contents.clear();
                        this.open_media_contents.clear();
                        // Media views embed the old server's token in their
                        // media URL; drop the surfaces so reopened tabs get a
                        // fresh URL.
                        let media_views: Vec<_> = this.file_media_views.drain().collect();
                        for (_, view) in media_views {
                            view.update(cx, |v, cx| v.close(cx));
                        }
                        this.open_diff_contents.clear();
                        this.changes_review_data.clear();
                        this.changes_review_expanded.clear();
                        this.file_tree_scrolls.clear();
                        this.file_tree_nodes = std::rc::Rc::from([]);
                        this.working_changes = std::rc::Rc::from([]);
                        this.git_badges = std::rc::Rc::new(std::collections::HashMap::new());
                        this.file_tree_selected_path = None;

                        // Reload data from new server
                        this.load_sessions(cx);
                        this.load_providers(cx);
                        this.load_projects(cx);
                        this.refresh_auth_status(cx);
                        // STT status belongs to the old server; reset it so the
                        // mic button doesn't claim the new server is configured
                        // before the refresh lands.
                        this.stt_status = None;
                        this.refresh_stt_status(cx);
                        this.fetch_usage(cx);
                        this.automations.clear();
                        this.webhooks.clear();
                        this.init_port_stream(cx);
                        this.sync_browser_cookies_to_server(cx);
                        this.init_automation_stream(cx);
                        this.init_webhook_stream(cx);
                        // Favourites are stored per server; refetch from the
                        // one just activated (same shape as bootstrap step 3).
                        let favorites_client = client.clone();
                        let favorites_entity = entity.clone();
                        cx.spawn(async move |_, cx| {
                            match favorites_client.model_favorites.list().await {
                                Ok(model_favorites) => {
                                    let _ = cx.update(|cx| {
                                        if let Some(app) = favorites_entity.upgrade() {
                                            app.update(cx, |this, cx| {
                                                this.favorites = std::rc::Rc::new(
                                                    model_favorites
                                                        .into_iter()
                                                        .map(|favorite: ModelFavorite| {
                                                            format!(
                                                                "{}:{}",
                                                                favorite.provider,
                                                                favorite.model_id
                                                            )
                                                        })
                                                        .collect(),
                                                );
                                                cx.notify();
                                            });
                                        }
                                    });
                                }
                                Err(error) => {
                                    log::warn!(
                                        "model favorites after environment switch: {error:#}"
                                    );
                                }
                            }
                        })
                        .detach();
                        // Point the device viewer at the new backend origin so
                        // stream/screenshot URLs follow the active server.
                        if let Some(ref computer) = this.computer_view {
                            computer.update(cx, |view, cx| view.connect(cx));
                        }
                        if let Some(ref device) = this.device_view {
                            let url = url.clone();
                            let token = crate::persistence::server_auth_token(&url);
                            device.update(cx, |view, cx| {
                                view.set_base_url(url, token, cx);
                            });
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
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

    /// Branch lookups for chats the active server just listed.
    pub(crate) fn refresh_active_session_branches(&mut self, all: bool, cx: &mut Context<Self>) {
        if let Some(env_id) = self.active_env_id.clone() {
            let sessions = self.sessions.to_vec();
            self.refresh_session_branches(env_id, sessions, all, cx);
        }
    }

    /// Re-read the checked-out branch of every chat's folder, on every server.
    pub(crate) fn refresh_all_session_branches(&mut self, cx: &mut Context<Self>) {
        for env in self.environments.clone() {
            let sessions = if self.is_env_active(&env.id) {
                Some(self.sessions.clone())
            } else {
                self.sessions_by_env.get(&env.id).cloned()
            };
            if let Some(sessions) = sessions {
                self.refresh_session_branches(env.id, sessions.to_vec(), true, cx);
            }
        }
    }

    /// Branch lookups for one server's chats. Worktree chats carry their own
    /// branch in the header; the rest cost one git call per distinct folder.
    /// `all` re-reads folders already known, otherwise only new chats are
    /// looked up.
    pub(crate) fn refresh_session_branches(
        &mut self,
        env_id: String,
        sessions: Vec<console_core::SessionHeader>,
        all: bool,
        cx: &mut Context<Self>,
    ) {
        let mut cwds: Vec<String> = sessions
            .iter()
            .filter(|s| !s.cwd.is_empty() && worktree_branch(s).is_none())
            .filter(|s| all || !self.branch_by_session.contains_key(&s.id))
            .map(|s| s.cwd.clone())
            .collect();
        cwds.sort();
        cwds.dedup();
        if cwds.is_empty() {
            return;
        }
        let Some(url) = self.env_url(&env_id) else {
            return;
        };
        cx.spawn(async move |entity, cx| {
            let client = client_for_env(&env_id, &url).await;
            let lookups = futures::future::join_all(cwds.iter().map(|cwd| {
                let client = &client;
                async move { client.git.get_status(Some(cwd)).await.ok().map(|s| s.branch) }
            }));
            let timeout = Box::pin(cx.background_executor().timer(Duration::from_secs(10)));
            let Either::Left((found, _)) =
                futures::future::select(Box::pin(lookups), timeout).await
            else {
                return;
            };
            let by_cwd: std::collections::HashMap<&String, String> = cwds
                .iter()
                .zip(found)
                .filter_map(|(cwd, branch)| Some((cwd, branch.filter(|b| !b.is_empty())?)))
                .collect();
            let found: Vec<(String, String)> = sessions
                .iter()
                .filter_map(|s| Some((s.id.clone(), by_cwd.get(&s.cwd)?.clone())))
                .collect();
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.branch_by_session.extend(found);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// The inactive server a chat lives on, or None when it is on the active one.
    pub(crate) fn inactive_env_for_session(&self, session_id: &str) -> Option<String> {
        if self.sessions.iter().any(|s| s.id == session_id) {
            return None;
        }
        self.sessions_by_env
            .iter()
            .find(|(env_id, list)| {
                !self.is_env_active(env_id) && list.iter().any(|s| s.id == session_id)
            })
            .map(|(env_id, _)| env_id.clone())
    }

    /// Pin, settle, read, rename or delete a chat on a server that is not the
    /// active one. The row changes at once; the request goes to that chat's own
    /// server, and its list is reloaded afterwards so the answer is the server's.
    pub(crate) fn remote_session_action(
        &mut self,
        env_id: String,
        session_id: String,
        action: RemoteSessionAction,
        cx: &mut Context<Self>,
    ) {
        let Some(url) = self.env_url(&env_id) else {
            return;
        };
        let Some(list) = self.sessions_by_env.get_mut(&env_id) else {
            return;
        };
        let now = chrono::Utc::now().timestamp_millis();
        let mut pin_to = false;
        let mut unread_to = false;
        match &action {
            RemoteSessionAction::Delete => {
                super::types::rc_slice_edit(list, |v| v.retain(|s| s.id != session_id));
            }
            _ => super::types::rc_slice_update(list, |sessions| {
                let Some(s) = sessions.iter_mut().find(|s| s.id == session_id) else {
                    return;
                };
                match &action {
                    RemoteSessionAction::TogglePin => {
                        pin_to = s.pinned_at.is_none();
                        s.pinned_at = pin_to.then_some(now);
                        if pin_to {
                            s.settled_at = None;
                        }
                    }
                    RemoteSessionAction::Settle(settled) => {
                        s.settled_at = settled.then_some(now);
                        if *settled {
                            s.pinned_at = None;
                        }
                    }
                    RemoteSessionAction::ToggleRead => {
                        unread_to = !s.unread;
                        s.unread = unread_to;
                    }
                    RemoteSessionAction::Rename(title) => s.title = title.clone(),
                    RemoteSessionAction::Delete => {}
                }
            }),
        }
        if matches!(action, RemoteSessionAction::Delete) {
            self.forget_session_caches(&env_id, &session_id);
        }
        self.refresh_dock_badge();
        cx.notify();

        cx.spawn(async move |entity, cx| {
            let client = client_for_env(&env_id, &url).await;
            let dto = |title: Option<String>, pinned: Option<bool>| console_core::UpdateSessionDto {
                title,
                pinned,
                ..Default::default()
            };
            let result = match action {
                RemoteSessionAction::TogglePin => client
                    .sessions
                    .update(&session_id, dto(None, Some(pin_to)))
                    .await
                    .map(|_| ()),
                RemoteSessionAction::Settle(true) => client.sessions.settle(&session_id).await,
                RemoteSessionAction::Settle(false) => client.sessions.unsettle(&session_id).await,
                RemoteSessionAction::ToggleRead if unread_to => {
                    client.sessions.mark_unread(&session_id).await
                }
                RemoteSessionAction::ToggleRead => client.sessions.mark_read(&session_id).await,
                RemoteSessionAction::Delete => client.sessions.delete(&session_id).await,
                RemoteSessionAction::Rename(title) => client
                    .sessions
                    .update(&session_id, dto(Some(title), None))
                    .await
                    .map(|_| ()),
            };
            if let Err(err) = &result {
                console_core::connections::shared().note_failure(&env_id, err);
            }
            let failure = result
                .err()
                .map(|err| format!("Unable to update the chat: {err:#}"));
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Some(message) = failure {
                            this.set_error(message, cx);
                        }
                        this.load_environment_sessions(env_id, cx);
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
        self.branch_by_session.remove(session_id);
        self.session_env_hint.remove(session_id);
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
                            if !this.is_env_active(&env_id) {
                                this.refresh_session_branches(
                                    env_id.clone(),
                                    sessions.clone(),
                                    false,
                                    cx,
                                );
                            }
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

    pub fn env_id_for_session(&self, session_id: &str) -> Option<String> {
        if self.sessions.iter().any(|s| s.id == session_id)
            && let Some(active) = &self.active_env_id
        {
            return Some(active.clone());
        }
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

    pub fn open_session_across_environments(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        let target_env = self.env_id_for_session(&session_id);
        if let Some(env_id) = target_env
            && self.active_env_id.as_deref() != Some(env_id.as_str())
        {
            self.pending_open_session_id = Some(session_id);
            self.activate_environment(env_id, cx);
            return;
        }
        self.select_and_open_session(session_id, cx);
    }

    pub fn merged_sidebar_data(
        &self,
    ) -> (
        std::rc::Rc<[console_core::SessionHeader]>,
        std::rc::Rc<[console_core::ProjectInfo]>,
        std::collections::HashMap<String, console_ui::layout::sidebar::SessionRowMeta>,
    ) {
        let multi = self.environments.len() > 1;
        let meta_for = |s: &console_core::SessionHeader, host: Option<&str>| {
            console_ui::layout::sidebar::SessionRowMeta {
                host: host.map(str::to_string),
                branch: worktree_branch(s)
                    .map(str::to_string)
                    .or_else(|| self.branch_by_session.get(&s.id).cloned()),
            }
        };

        if !multi {
            let meta = self
                .sessions
                .iter()
                .map(|s| (s.id.clone(), meta_for(s, None)))
                .collect();
            return (self.sessions.clone(), self.projects.clone(), meta);
        }

        let mut merged_sessions = Vec::new();
        let mut merged_projects = Vec::new();
        let mut seen_sessions = std::collections::HashSet::new();
        let mut seen_projects = std::collections::HashSet::new();
        let mut row_meta = std::collections::HashMap::new();

        // The live lists are emptied while a server switch loads, so fall back
        // to the cached copy to keep the sidebar from blinking out.
        let sessions_of = |env_id: &str| {
            if self.active_env_id.as_deref() == Some(env_id) && !self.sessions.is_empty() {
                Some(&self.sessions)
            } else {
                self.sessions_by_env.get(env_id)
            }
        };
        // Order follows the server list and never changes with the active
        // server; the active server only wins when two report the same chat.
        let active_ids: std::collections::HashSet<&str> = self
            .active_env_id
            .as_deref()
            .and_then(|id| sessions_of(id))
            .map(|s| s.iter().map(|s| s.id.as_str()).collect())
            .unwrap_or_default();

        for env in &self.environments {
            if let Some(filter) = self.sidebar_env_filter.as_deref()
                && env.id != filter
            {
                continue;
            }
            let is_active = self.active_env_id.as_deref() == Some(env.id.as_str());
            if let Some(sessions) = sessions_of(&env.id) {
                for s in sessions.iter() {
                    if !is_active && active_ids.contains(s.id.as_str()) {
                        continue;
                    }
                    if seen_sessions.insert(s.id.clone()) {
                        merged_sessions.push(s.clone());
                        row_meta.insert(s.id.clone(), meta_for(s, Some(&env.name)));
                    }
                }
            }
            let projects = if is_active && !self.projects.is_empty() {
                Some(&self.projects)
            } else {
                self.projects_by_env.get(&env.id)
            };
            if let Some(projects) = projects {
                for p in projects.iter() {
                    if seen_projects.insert(p.id.clone()) {
                        merged_projects.push(p.clone());
                    }
                }
            }
        }

        (
            std::rc::Rc::from(merged_sessions),
            std::rc::Rc::from(merged_projects),
            row_meta,
        )
    }
}
