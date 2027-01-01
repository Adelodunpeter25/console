use super::ConsoleDesktopApp;
use crate::persistence::store::{
    PersistedEnvironment, PersistedEnvironmentsState, save_environments,
};
use console_ui::settings::{EnvironmentRow, ProbeState};
use gpui::Context;
use serde::{Deserialize, Serialize};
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
        .upsert(
            env_id,
            url,
            super::account::token_for_env(env_id, url).await,
        )
        .await
}

/// What the settings pages show for a server's status.
fn probe_state_for(status: console_core::ServerStatus) -> ProbeState {
    match status {
        console_core::ServerStatus::Unknown => ProbeState::Unknown,
        console_core::ServerStatus::Probing => ProbeState::Probing,
        console_core::ServerStatus::Online => ProbeState::Ok,
        console_core::ServerStatus::Unauthorized => ProbeState::NotPaired,
        console_core::ServerStatus::Reconnecting => ProbeState::Reconnecting,
        console_core::ServerStatus::Offline => ProbeState::Failed,
    }
}

impl Environment {
    /// A server seeded only when explicitly configured for development. A
    /// first run with no saved servers shows none; the desktop does not assume
    /// a local backend until it ships one.
    pub fn from_configured_url() -> Option<Self> {
        std::env::var("CONSOLE_BACKEND_URL").ok().map(|url| Self {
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
        cx: &mut Context<Self>,
    ) {
        let saved_last_chat = persisted
            .as_ref()
            .and_then(|state| state.last_chat_server_id.clone());
        let persisted_pr_server = persisted
            .as_ref()
            .and_then(|state| state.pull_requests_server_id.clone());
        let persisted_pr_filters = persisted
            .as_ref()
            .and_then(|state| state.pull_requests_filters.clone());
        let persisted_last_project = persisted
            .as_ref()
            .and_then(|state| state.last_chat_project_id.clone());
        let persisted_sidebar_env = persisted
            .as_ref()
            .and_then(|state| state.sidebar_env_filter.clone());
        let persisted_sidebar_project = persisted
            .as_ref()
            .map(|state| state.sidebar_project_filter.clone())
            .unwrap_or_default();
        let persisted_selected_server = persisted
            .as_ref()
            .and_then(|state| state.selected_server_id.clone());
        // Only write back when something actually changed: this runs on every
        // launch and a save is a full store read + rewrite.
        let mut mutated = false;
        let saved_chat_servers = persisted
            .as_ref()
            .map(|state| state.chat_servers.clone())
            .unwrap_or_default();
        if let Some(state) = persisted
            && !state.environments.is_empty()
        {
            self.environments = state
                .environments
                .into_iter()
                .map(|e| Environment {
                    id: e.id,
                    name: e.name,
                    url: e.url,
                })
                .collect();
        }
        // Which server each chat lives on, restored before anything is fetched:
        // a restored workspace names its chats, and no server has answered yet
        // at this point. A server removed since is skipped, so a stale entry
        // can only say "unknown", never "the wrong one".
        for (session_id, server_id) in saved_chat_servers {
            if self.environments.iter().any(|e| e.id == server_id) {
                self.session_env_hint.insert(session_id, server_id);
            }
        }
        if self.environments.is_empty()
            && let Some(env) = Environment::from_configured_url()
        {
            self.environments = vec![env];
            mutated = true;
        }
        // A saved server that was removed since is simply not used.
        self.last_chat_server_id =
            saved_last_chat.filter(|id| self.environments.iter().any(|e| &e.id == id));
        self.pull_requests_server_id =
            persisted_pr_server.filter(|id| self.environments.iter().any(|e| &e.id == id));
        self.pull_requests_filters = persisted_pr_filters;
        self.last_chat_project_id = persisted_last_project;
        self.selected_server_id =
            persisted_selected_server.filter(|id| self.environments.iter().any(|e| &e.id == id));
        self.sidebar_env_filter =
            persisted_sidebar_env.filter(|id| self.environments.iter().any(|e| &e.id == id));
        // The project filter is restored as saved: its projects arrive with
        // the server lists, and only a server removal clears it.
        self.sidebar_project_filter = persisted_sidebar_project.into_iter().collect();
        if mutated {
            self.save_persisted_environments();
        }

        // Every saved server is registered, so a lookup by id never misses.
        let registrations: Vec<(String, String)> = self
            .environments
            .iter()
            .map(|e| (e.id.clone(), e.url.clone()))
            .collect();
        cx.spawn(async move |entity, cx| {
            futures::future::join_all(
                registrations
                    .iter()
                    .map(|(id, url)| client_for_env(id, url)),
            )
            .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        // Restored chats asked before their server had a
                        // client; their owners are known from the last run.
                        this.resume_pending_chat_loads(cx);
                        this.refresh_server_bound_clients(cx);
                        this.restart_active_server_work(cx);
                        this.sync_browser_cookies_to_server(cx);
                    });
                }
            });
        })
        .detach();

        // The lists double as the check that each server answers, so nothing
        // else is asked just to find that out.
        for env in &self.environments {
            self.env_probes.insert(env.id.clone(), ProbeState::Probing);
        }
        self.paint_saved_lists(cx);
        self.load_all_environment_sessions(cx);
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
        save_environments(PersistedEnvironmentsState {
            environments,
            last_chat_server_id: self.last_chat_server_id.clone(),
            pull_requests_server_id: self.pull_requests_server_id.clone(),
            pull_requests_filters: self.pull_requests_filters.clone(),
            last_chat_project_id: self.last_chat_project_id.clone(),
            sidebar_env_filter: self.sidebar_env_filter.clone(),
            sidebar_project_filter: self.sidebar_project_filter.iter().cloned().collect(),
            selected_server_id: self.selected_server_id.clone(),
            chat_servers: self.known_chat_servers(),
        });
    }

    pub fn environment_rows(&self) -> Vec<EnvironmentRow> {
        self.environments
            .iter()
            .map(|e| {
                let probe_state = self
                    .env_probes
                    .get(&e.id)
                    .copied()
                    .unwrap_or(ProbeState::Unknown);
                EnvironmentRow {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    url: e.url.clone(),
                    probe_state,
                }
            })
            .collect()
    }

    /// Re-check every server the sidebar shows as unreachable: mark it
    /// checking, fetch its list (the real proof the server and auth work),
    /// and restart its event stream. A list answer clears the sidebar strip
    /// even if the stream is still connecting.
    pub(crate) fn retry_unreachable_servers(&mut self, cx: &mut Context<Self>) {
        let failed: Vec<String> = self
            .environment_rows()
            .into_iter()
            .filter(|row| row.probe_state == ProbeState::Failed)
            .map(|row| row.id)
            .collect();
        for env_id in &failed {
            self.bus_streams.remove(env_id);
            self.env_probes.insert(env_id.clone(), ProbeState::Probing);
            console_core::connections::shared().begin_reconnect(env_id);
        }
        for env_id in failed {
            self.load_environment_sessions(env_id, cx);
        }
        self.sync_bus_streams(cx);
        cx.notify();
    }

    /// A window returning after a long absence restarts its streams instead of
    /// treating stale sockets as an outage. The offline grace starts fresh.
    pub(crate) fn reconnect_after_inactivity(&mut self, cx: &mut Context<Self>) {
        let env_ids: Vec<String> = self.environments.iter().map(|e| e.id.clone()).collect();
        for env_id in &env_ids {
            console_core::connections::shared().begin_reconnect(env_id);
        }
        self.bus_streams.clear();
        self.sync_bus_streams(cx);
        for env_id in env_ids {
            self.sync_probe_state(&env_id);
        }
        cx.notify();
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
        self.sync_bus_streams(cx);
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

            if url_changed {
                // The server answers from a new address: the
                // settings data read from the old one are dropped, and its
                // client is rebuilt before anything asks it for more.
                self.sessions_by_env.remove(&env_id);
                self.bus_header_servers.remove(&env_id);
                // An account server is the same one at any of its addresses.
                if !env_id.starts_with("acct-") {
                    crate::persistence::cache::remove_server(&env_id);
                    self.catalogs.remove(&env_id);
                }
                if let Some(removed) = self.projects_by_env.remove(&env_id) {
                    let gone: std::collections::HashSet<String> =
                        removed.iter().map(|p| p.id.clone()).collect();
                    self.sidebar_project_filter.retain(|id| !gone.contains(id));
                }
                // A different address is a different server sequence: a kept
                // cursor could make the new server replay from the wrong place.
                self.bus_cursors.remove(&env_id);
                self.bus_versions
                    .retain(|(server, _, _), _| server != &env_id);
                let was_selected = self.starting_server_id().as_deref() == Some(env_id.as_str());
                if was_selected {
                    self.stt.update(cx, |stt, _| stt.status = None);
                    self.github_repos = None;
                    self.github_repos_loaded = false;
                    self.github_repos_loading = false;
                    self.github_repos_generation += 1;
                }
                let rebuild_id = env_id.clone();
                cx.spawn(async move |entity, cx| {
                    client_for_env(&rebuild_id, &url).await;
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                if was_selected {
                                    this.refresh_server_bound_clients(cx);
                                    this.restart_active_server_work(cx);
                                    this.refresh_draft_session_ids(cx);
                                    this.fetch_usage(cx);
                                    this.load_providers(cx);
                                    this.sync_browser_cookies_to_server(cx);
                                }
                                cx.notify();
                            });
                        }
                    });
                })
                .detach();
            }

            self.probe_environment(env_id, cx);
            self.load_all_environment_sessions(cx);
            self.sync_bus_streams(cx);
            crate::window::broadcast_settings_refresh(cx);
            cx.notify();
        }
    }

    pub fn remove_environment(&mut self, env_id: String, cx: &mut Context<Self>) {
        // Its chats leave with it, along with their tabs and cached state.
        let owned: Vec<String> = self
            .sessions_by_env
            .get(&env_id)
            .map(|list| list.iter().map(|s| s.id.clone()).collect())
            .unwrap_or_default();
        for session_id in &owned {
            self.close_session_chat_tabs(session_id, cx);
            self.wake_records.remove(session_id);
        }
        if self.selected_server_id.as_deref() == Some(env_id.as_str()) {
            self.selected_server_id = None;
        }
        if self.last_chat_server_id.as_deref() == Some(env_id.as_str()) {
            self.last_chat_server_id = None;
        }
        if self.pull_requests_server_id.as_deref() == Some(env_id.as_str()) {
            self.pull_requests_server_id = None;
        }
        self.forget_server_drafts(&env_id);
        self.environments.retain(|e| e.id != env_id);
        self.env_probes.remove(&env_id);
        console_core::connections::shared().remove(&env_id);
        crate::persistence::cache::remove_server(&env_id);
        self.catalogs.remove(&env_id);
        self.bus_header_servers.remove(&env_id);
        self.sessions_by_env.remove(&env_id);
        if let Some(removed) = self.projects_by_env.remove(&env_id) {
            let gone: std::collections::HashSet<String> =
                removed.iter().map(|p| p.id.clone()).collect();
            self.sidebar_project_filter.retain(|id| !gone.contains(id));
        }
        self.session_env_hint.retain(|_, hinted| hinted != &env_id);
        self.session_layouts_cache
            .retain(|(env, _), _| env != &env_id);
        self.answered_servers.remove(&env_id);
        self.partial_session_lists.remove(&env_id);
        self.chat_moves.forget_server(&env_id);
        // The chat->server map and the per-chat media clients named a server
        // that is gone; the next chat shown re-binds them.
        self.session_env_hint.retain(|_, hinted| hinted != &env_id);
        let orphaned: Vec<String> = self
            .pending_chat_loads
            .iter()
            .map(|(_, session)| session.clone())
            .collect();
        for session in orphaned {
            console_ui::chat::clear_session_image_client(&session);
            console_ui::chat::clear_session_html_client(&session);
        }
        self.pending_chat_loads.clear();
        self.sync_bus_streams(cx);
        if self.sidebar_env_filter.as_deref() == Some(&env_id) {
            self.sidebar_env_filter = None;
        }
        self.save_persisted_environments();
        crate::window::broadcast_settings_refresh(cx);
        cx.notify();
    }

    /// Point the pieces that hold one client at the server a page shows. They
    /// are shared widgets, not chats, so they follow the starting server; a chat
    /// opened later points the chat-bound ones at its own server.
    pub(crate) fn refresh_server_bound_clients(&mut self, cx: &mut Context<Self>) {
        let client = self.client_for_selected_server();
        console_ui::chat::set_workspace_image_client(&client);
        console_ui::chat::set_html_render_client(&client);
        self.quick_open_palette
            .update(cx, |p, _| p.set_client(client.clone()));
        self.global_search_panel
            .update(cx, |p, _| p.set_client(client.clone()));
        self.project_browse_palette
            .update(cx, |p, _| p.set_client(client.clone()));
    }

    /// Streams and loads that must talk to whichever server is active now.
    /// Run after the active client changes, and once at startup when it is set.
    pub(crate) fn restart_active_server_work(&mut self, cx: &mut Context<Self>) {
        self.sync_bus_streams(cx);
        self.refresh_auth_status(cx);
        self.refresh_stt_status(cx);
    }

    pub(crate) fn env_url(&self, env_id: &str) -> Option<String> {
        self.environments
            .iter()
            .find(|e| e.id == env_id)
            .map(|e| e.url.clone())
    }

    pub fn load_all_environment_sessions(&mut self, cx: &mut Context<Self>) {
        // The first load waits once for the minimal startup fetch, so its
        // requests carry tokens instead of racing ahead. Later refreshes
        // never wait. Mirrors the Android first-load gate.
        let state = self.account.read(cx);
        let primed = !state.startup_servers.is_empty()
            || state
                .refreshed_at
                .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60));
        // A persisted token on every saved server means no minting is needed,
        // so waiting for the control plane would only slow the first paint.
        if !primed && !self.environments.is_empty() {
            let directory = crate::persistence::store::storage_directory();
            let now = super::account::now_ms_pub();
            let covered = self.environments.iter().all(|env| {
                console_core::utils::server_auth_store::valid_token_for(
                    &directory,
                    &env.url,
                    now + 60_000,
                )
                .is_some()
            });
            if covered {
                for env in self.environments.clone() {
                    self.load_environment_sessions(env.id, cx);
                }
                return;
            }
        }
        if primed {
            for env in self.environments.clone() {
                self.load_environment_sessions(env.id, cx);
            }
            return;
        }
        if !super::account::startup_is_ready() {
            cx.spawn(async move |entity, cx| {
                super::account::await_startup_ready().await;
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            for env in this.environments.clone() {
                                this.load_environment_sessions(env.id, cx);
                            }
                        });
                    }
                });
            })
            .detach();
            return;
        }
        for env in self.environments.clone() {
            self.load_environment_sessions(env.id, cx);
        }
    }

    pub fn load_environment_sessions(&mut self, env_id: String, cx: &mut Context<Self>) {
        let Some(url) = self.env_url(&env_id) else {
            return;
        };
        // Already fetching this server's list: ask again once it lands, so the
        // newest state is read, without a request per event in a burst.
        if !self.session_reload_inflight.insert(env_id.clone()) {
            self.session_reload_queued.insert(env_id);
            return;
        }
        // Chats known when the request left: one created while it was in
        // flight is missing from a response that raced it.
        let known_at_request: std::collections::HashSet<String> =
            self.sessions_iter().map(|s| s.id.clone()).collect();
        cx.spawn(async move |entity, cx| {
            let client = client_for_env(&env_id, &url).await;
            let connections = console_core::connections::shared();
            // A server that accepts and then goes silent fails these on its
            // own; a long list that keeps arriving is left to finish.
            let (sessions_res, projects_res) = futures::join!(
                client.sessions.list_with_cursor(None, None, None),
                client.projects.list()
            );
            let failed = sessions_res.is_err();
            match &sessions_res {
                Ok(_) => connections.mark_online(&env_id),
                Err(err) => {
                    log::warn!("Failed to load sessions from environment {env_id}: {err:#}");
                }
            }
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        // Removed or re-pointed while the request was in flight.
                        if this.env_url(&env_id).as_deref() != Some(url.as_str()) {
                            this.finish_session_reload(&env_id, cx);
                            return;
                        }
                        // Only a real change repaints: most answers repeat what
                        // is already shown, and redrawing for those made the
                        // whole window flicker whenever another server was busy.
                        let probe_before = this.env_probes.get(&env_id).cloned();
                        this.sync_probe_state(&env_id);
                        let mut changed = this.env_probes.get(&env_id) != probe_before.as_ref();
                        if let Ok(projects) = projects_res
                            && this
                                .projects_by_env
                                .get(&env_id)
                                .is_none_or(|current| current.as_ref() != projects.as_slice())
                        {
                            this.projects_by_env
                                .insert(env_id.clone(), std::rc::Rc::from(projects));
                            this.schedule_list_save(&env_id, cx);
                            changed = true;
                        }
                        if let Ok(list) = sessions_res {
                            let sessions = list.sessions;
                            if list.has_more {
                                this.partial_session_lists.insert(env_id.clone());
                            } else {
                                this.partial_session_lists.remove(&env_id);
                            }
                            if let Some(seq) = list.seq {
                                this.advance_bus_cursor(&env_id, seq);
                            }
                            this.sync_bus_streams(cx);
                            // Scoped to this server: a chat created on another
                            // server must not make this answer look fresh.
                            let created_meanwhile =
                                sessions.iter().any(|s| !known_at_request.contains(&s.id));
                            let same = this
                                .sessions_by_env
                                .get(&env_id)
                                .is_some_and(|current| current.as_ref() == sessions.as_slice());
                            // Always applied: it also reads the open chat when
                            // the window has just come back to the front.
                            this.set_session_list(&env_id, sessions, cx);
                            if this.boot_server_id.as_deref() == Some(env_id.as_str()) {
                                this.boot_server_id = None;
                                this.adopt_boot_project(cx);
                            }
                            if !same {
                                changed = true;
                                // Both sweeps read every server's lists, so they
                                // wait for all of them: a server that is slow or
                                // offline at launch would otherwise look like it
                                // has no chats, and its desks and remembered
                                // positions would be dropped for good.
                                if !this.servers_still_unanswered() {
                                    // Chats that no longer exist cannot be
                                    // restored to, so their positions are
                                    // dropped.
                                    this.prune_transcript_scroll_positions(cx);
                                    // A worktree whose chats are all gone loses
                                    // its workspace too, unless the response may
                                    // predate a chat just created (it would look
                                    // dead).
                                    if !created_meanwhile {
                                        this.sweep_dead_workspaces(None, cx);
                                    }
                                }
                            }
                        }
                        if changed {
                            cx.notify();
                        }
                        this.finish_session_reload(&env_id, cx);
                        if failed {
                            this.retry_session_reload(env_id, cx);
                        }
                    });
                }
            });
        })
        .detach();
    }

    /// Ask for a list that failed to load once more in a while: the regular
    /// refresh is minutes away.
    fn retry_session_reload(&mut self, env_id: String, cx: &mut Context<Self>) {
        const RETRY_DELAY: Duration = Duration::from_secs(20);
        if !self.session_reload_retry.insert(env_id.clone()) {
            return;
        }
        cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(RETRY_DELAY).await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.session_reload_retry.remove(&env_id);
                        this.load_environment_sessions(env_id, cx);
                    });
                }
            });
        })
        .detach();
    }

    /// A server's list fetch ended. If something asked for it again meanwhile,
    /// fetch once more now.
    fn finish_session_reload(&mut self, env_id: &str, cx: &mut Context<Self>) {
        self.session_reload_inflight.remove(env_id);
        if self.session_reload_queued.remove(env_id) {
            self.load_environment_sessions(env_id.to_string(), cx);
        }
    }

    /// Drop everything remembered about a chat that no longer exists.
    pub(crate) fn forget_session_caches(&mut self, env_id: &str, session_id: &str) {
        self.session_layouts_cache
            .remove(&(env_id.to_string(), session_id.to_string()));
        crate::persistence::cache::remove_chat(env_id, session_id);
        self.unsent_prompts.remove(session_id);
        self.forget_unsynced_draft(session_id, i64::MAX);
        self.pending_chat_loads
            .retain(|(_, pending)| pending != session_id);
        self.chat_load_retried.remove(session_id);
        self.agent_browser_tabs.remove(session_id);
        self.agent_browser_tabs_fetched_at.remove(session_id);
        self.agent_browser_previews.remove(session_id);
        console_ui::chat::clear_session_image_client(session_id);
        console_ui::chat::clear_session_html_client(session_id);
        if self.session_env_hint.remove(session_id).is_some() {
            self.save_persisted_environments();
        }
    }

    /// Which server owns a chat. The saved server order decides, not map order:
    /// two runs of the app must answer the same question the same way, and the
    /// lists are searched before the hint so a stale hint never outlives the
    /// truth.
    pub fn env_id_for_session(&self, session_id: &str) -> Option<String> {
        self.environments
            .iter()
            .find(|env| {
                self.sessions_by_env
                    .get(&env.id)
                    .is_some_and(|sessions| sessions.iter().any(|s| s.id == session_id))
            })
            .map(|env| env.id.clone())
            .or_else(|| {
                self.session_env_hint
                    .get(session_id)
                    .filter(|env_id| self.environments.iter().any(|e| &&e.id == env_id))
                    .cloned()
            })
    }

    /// Remember which server owns a chat, and save it so the next launch can
    /// fetch the chat before any server has listed it.
    pub(crate) fn record_chat_server(&mut self, session_id: &str, server_id: &str) {
        if self.session_env_hint.get(session_id).map(String::as_str) == Some(server_id) {
            return;
        }
        self.session_env_hint
            .insert(session_id.to_string(), server_id.to_string());
        self.save_persisted_environments();
    }

    /// Every chat id with a known server: the live lists first, then the hints
    /// for chats no list holds yet.
    fn known_chat_servers(&self) -> std::collections::HashMap<String, String> {
        let mut owners: std::collections::HashMap<String, String> = self
            .environments
            .iter()
            .filter_map(|env| self.sessions_by_env.get(&env.id).map(|list| (env, list)))
            .flat_map(|(env, list)| list.iter().map(move |s| (s.id.clone(), env.id.clone())))
            .collect();
        for (session_id, server_id) in &self.session_env_hint {
            owners
                .entry(session_id.clone())
                .or_insert_with(|| server_id.clone());
        }
        owners
    }

    /// True while some saved server has not answered with its chat list yet.
    /// Pruning that reads every server's list must wait: a slow or offline
    /// server's chats look deleted until it answers.
    pub(crate) fn servers_still_unanswered(&self) -> bool {
        self.environments
            .iter()
            .any(|env| !self.answered_servers.contains(&env.id))
    }

    /// Whether the sidebar should show its first-load skeleton: it has no
    /// chats to show yet and some server has not answered its first list.
    /// A server confirmed unreachable stops holding the skeleton up — the
    /// offline strip already explains that case, and an empty account whose
    /// servers all answered shows the empty state instead.
    pub(crate) fn sidebar_initial_loading(&self) -> bool {
        if self.sessions_iter().next().is_some() {
            return false;
        }
        self.environments.iter().any(|env| {
            !self.answered_servers.contains(&env.id)
                && self.env_probes.get(&env.id).copied() != Some(ProbeState::Failed)
        })
    }

    /// Open a chat from any server. Nothing is switched, parked or reloaded: the
    /// chat's server comes from the chat, and its desk opens as for any chat.
    pub fn open_session_across_environments(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.select_and_open_session(session_id, cx);
    }

    pub fn merged_lists(&self) -> console_core::MergedLists {
        let empty: std::rc::Rc<[console_core::SessionListItem]> = std::rc::Rc::from([]);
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
        console_core::merge_server_lists(&lists, self.sidebar_env_filter.as_deref())
    }

    /// The picked projects as ids of `visible`. A repository joined across
    /// servers goes by a different id once the environment narrows the list, so
    /// a pick follows its key to the copy in view.
    fn resolve_project_picks(
        &self,
        visible: &[console_core::ProjectInfo],
    ) -> std::collections::HashSet<String> {
        self.sidebar_project_filter
            .iter()
            .map(|id| self.resolve_project_pick(id, visible))
            .collect()
    }

    fn resolve_project_pick(&self, id: &str, visible: &[console_core::ProjectInfo]) -> String {
        if visible.iter().any(|p| p.id == id) {
            return id.to_string();
        }
        let key = self
            .projects_by_env
            .values()
            .flat_map(|list| list.iter())
            .find(|p| p.id == id)
            .map(|p| p.project_key.as_str())
            .filter(|key| !key.is_empty());
        let mut matches = visible
            .iter()
            .filter(|p| key == Some(p.project_key.as_str()));
        match (matches.next(), matches.next()) {
            (Some(only), None) => only.id.clone(),
            _ => id.to_string(),
        }
    }

    pub fn sidebar_project_picks(&self) -> std::collections::HashSet<String> {
        self.resolve_project_picks(&self.merged_lists().projects)
    }

    pub fn toggle_sidebar_project_filter(&mut self, id: String) {
        let visible = self.merged_lists().projects;
        let same: Vec<String> = self
            .sidebar_project_filter
            .iter()
            .filter(|picked| self.resolve_project_pick(picked, &visible) == id)
            .cloned()
            .collect();
        if same.is_empty() {
            self.sidebar_project_filter.insert(id);
        } else {
            for picked in same {
                self.sidebar_project_filter.remove(&picked);
            }
        }
    }

    /// Projects the filter menu offers: every project of the servers in view,
    /// whatever project is currently picked. Projects sharing a name carry their
    /// server or folder so they can be told apart.
    pub fn sidebar_filter_projects(&self) -> Vec<console_core::ProjectInfo> {
        let mut projects = self.merged_lists().projects;
        // Projects picked before the environment narrowed the list still have
        // to resolve to names for the chips and the menu.
        let missing: Vec<String> = self
            .resolve_project_picks(&projects)
            .into_iter()
            .filter(|id| !projects.iter().any(|p| &p.id == id))
            .collect();
        for id in missing {
            if let Some(picked) = self
                .projects_by_env
                .values()
                .flat_map(|list| list.iter())
                .find(|p| p.id == id)
            {
                projects.push(picked.clone());
            }
        }
        self.label_same_named_projects(&mut projects);
        projects
    }

    fn label_same_named_projects(&self, projects: &mut [console_core::ProjectInfo]) {
        let server_of = |id: &str| {
            self.environments
                .iter()
                .find(|env| {
                    self.projects_by_env
                        .get(&env.id)
                        .is_some_and(|list| list.iter().any(|p| p.id == id))
                })
                .map(|env| env.name.as_str())
        };
        let mut by_name = std::collections::HashMap::<String, Vec<usize>>::new();
        for (index, project) in projects.iter().enumerate() {
            by_name.entry(project.name.clone()).or_default().push(index);
        }
        for indexes in by_name.into_values().filter(|indexes| indexes.len() > 1) {
            let servers: std::collections::HashSet<_> = indexes
                .iter()
                .map(|&i| server_of(&projects[i].id))
                .collect();
            let by_server = servers.len() == indexes.len();
            for i in indexes {
                let label = if by_server {
                    server_of(&projects[i].id).map(str::to_string)
                } else {
                    std::path::Path::new(&projects[i].path)
                        .parent()
                        .map(|parent| parent.display().to_string())
                };
                if let Some(label) = label {
                    projects[i].name = format!("{} · {label}", projects[i].name);
                }
            }
        }
    }

    /// [`Self::build_merged_sidebar_data`], reused while no list, server or
    /// filter has changed. It runs every frame, and rebuilding copies and
    /// cross-matches every chat and project.
    pub fn merged_sidebar_data(&self) -> MergedSidebarData {
        let key = SidebarKey {
            servers: self
                .environments
                .iter()
                .map(|env| {
                    (
                        env.id.clone(),
                        env.name.clone(),
                        self.sessions_by_env.get(&env.id).cloned(),
                        self.projects_by_env.get(&env.id).cloned(),
                    )
                })
                .collect(),
            env_filter: self.sidebar_env_filter.clone(),
            project_filter: {
                let mut picks: Vec<String> = self.sidebar_project_filter.iter().cloned().collect();
                picks.sort();
                picks
            },
        };
        let mut memo = self.sidebar_memo.borrow_mut();
        if let Some((cached_key, data)) = memo.as_ref()
            && *cached_key == key
        {
            return data.clone();
        }
        let data = self.build_merged_sidebar_data();
        *memo = Some((key, data.clone()));
        data
    }

    fn build_merged_sidebar_data(&self) -> MergedSidebarData {
        use console_core::ProjectInfoExt;
        let mut merged = self.merged_lists();
        if !self.sidebar_project_filter.is_empty() {
            let picks = self.resolve_project_picks(&merged.projects);
            let picked: Vec<console_core::ProjectInfo> = merged
                .projects
                .iter()
                .filter(|p| picks.contains(&p.id))
                .cloned()
                .collect();
            // A picked project that is not on a server in view matches nothing,
            // rather than the filter silently turning off for it.
            let general = picks.contains(console_ui::layout::NO_PROJECT_KEY);
            merged.sessions.retain(|s| {
                picked.iter().any(|p| p.matches_session(s)) || (general && s.project_id.is_none())
            });
            merged.projects.retain(|p| picks.contains(&p.id));
        }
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

pub type MergedSidebarData = (
    std::rc::Rc<[console_core::SessionListItem]>,
    std::rc::Rc<[console_core::ProjectInfo]>,
    std::collections::HashMap<String, console_ui::layout::sidebar::SessionRowMeta>,
);

type ServerListsKey = (
    String,
    String,
    Option<std::rc::Rc<[console_core::SessionListItem]>>,
    Option<std::rc::Rc<[console_core::ProjectInfo]>>,
);

/// What the merged sidebar lists are built from. Lists are compared by
/// allocation. Holding them here also keeps `rc_slice_update` from editing a
/// list in place, so every edit shows up as a new allocation.
pub struct SidebarKey {
    servers: Vec<ServerListsKey>,
    env_filter: Option<String>,
    project_filter: Vec<String>,
}

impl PartialEq for SidebarKey {
    fn eq(&self, other: &Self) -> bool {
        fn same<T>(a: &Option<std::rc::Rc<[T]>>, b: &Option<std::rc::Rc<[T]>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => std::rc::Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        self.env_filter == other.env_filter
            && self.project_filter == other.project_filter
            && self.servers.len() == other.servers.len()
            && self
                .servers
                .iter()
                .zip(&other.servers)
                .all(|(a, b)| a.0 == b.0 && a.1 == b.1 && same(&a.2, &b.2) && same(&a.3, &b.3))
    }
}
