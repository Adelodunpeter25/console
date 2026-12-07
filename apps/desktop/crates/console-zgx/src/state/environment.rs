//! Plain server/environment state, ported from the GPUI desktop's
//! `state/environments` and `state/server_lists` modules. Lists are held per
//! server; readers resolve the owner of a chat or project instead of using a
//! single live copy.

use std::collections::{HashMap, HashSet};

use console_core::{
    ConsoleClient, ConsoleSettings, MergedLists, ProjectInfo, ProjectInfoExt, ServerLists,
    ServerStatus, SessionHeaderExt, SessionListItem,
};

use crate::server_config::ServerConfig;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Environment {
    pub id: String,
    pub name: String,
    pub url: String,
}

impl Environment {
    pub fn new(id: impl Into<String>, name: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            url: url.into(),
        }
    }

    /// A server saved by the zgx shell, whose config names the server.
    pub fn from_server_config(server: &ServerConfig) -> Self {
        Self::new(server.name.clone(), server.name.clone(), server.url.clone())
    }

    /// Development-only seed: no server is assumed unless explicitly set.
    pub fn from_configured_url() -> Option<Self> {
        std::env::var("CONSOLE_BACKEND_URL")
            .ok()
            .map(|url| Self::new("default-local", "Local Server", url))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeState {
    Unknown,
    Probing,
    Ok,
    Reconnecting,
    Failed,
}

/// A 401 means the server answered: the device just has not paired yet.
pub fn probe_state_for(status: ServerStatus) -> ProbeState {
    match status {
        ServerStatus::Unknown => ProbeState::Unknown,
        ServerStatus::Probing => ProbeState::Probing,
        ServerStatus::Online | ServerStatus::Unauthorized => ProbeState::Ok,
        ServerStatus::Reconnecting => ProbeState::Reconnecting,
        ServerStatus::Offline => ProbeState::Failed,
    }
}

#[derive(Clone, Debug)]
pub struct EnvironmentRow {
    pub id: String,
    pub name: String,
    pub url: String,
    pub probe_state: ProbeState,
}

/// Saved state read at startup. Own persistence stays outside this module.
#[derive(Clone, Debug, Default)]
pub struct PersistedEnvironmentState {
    pub environments: Vec<Environment>,
    pub last_chat_server_id: Option<String>,
    pub chat_servers: HashMap<String, String>,
}

/// One response from a server's list endpoints.
#[derive(Clone, Debug)]
pub struct ServerLoad {
    pub env_id: String,
    pub sessions: Vec<SessionListItem>,
    pub seq: Option<i64>,
    pub projects: Vec<ProjectInfo>,
}

/// Coalesces repeated list requests into one in-flight fetch per server.
#[derive(Clone, Debug, Default)]
pub struct ReloadQueue {
    pub inflight: HashSet<String>,
    pub queued: HashSet<String>,
}

impl ReloadQueue {
    /// `false` means a fetch is already running and this one should be queued.
    pub fn begin(&mut self, env_id: &str) -> bool {
        self.inflight.insert(env_id.to_owned())
    }

    pub fn queue(&mut self, env_id: &str) {
        self.queued.insert(env_id.to_owned());
    }

    /// Returns the id to fetch again after the current one finishes.
    pub fn finish(&mut self, env_id: &str) -> Option<String> {
        self.inflight.remove(env_id);
        self.queued.take(env_id)
    }
}

/// Per-server lists, probe states, remembered chat owners and picks.
#[derive(Clone, Debug, Default)]
pub struct EnvironmentState {
    pub environments: Vec<Environment>,
    pub sessions: HashMap<String, Vec<SessionListItem>>,
    pub projects: HashMap<String, Vec<ProjectInfo>>,
    pub probes: HashMap<String, ProbeState>,
    pub chat_servers: HashMap<String, String>,
    pub selected_server_id: Option<String>,
    pub sidebar_filter: Option<String>,
    pub last_chat_server_id: Option<String>,
    pub answered: HashSet<String>,
    pub cursors: HashMap<String, i64>,
    pub reloads: ReloadQueue,
}

impl EnvironmentState {
    pub fn new(persisted: PersistedEnvironmentState) -> Self {
        let mut state = Self::default();
        if !persisted.environments.is_empty() {
            state.environments = persisted.environments;
        }
        if state.environments.is_empty()
            && let Some(env) = Environment::from_configured_url()
        {
            state.environments.push(env);
        }
        let known = |id: &str| state.environments.iter().any(|env| env.id == id);
        state.last_chat_server_id = persisted.last_chat_server_id.filter(|id| known(id));
        for (session, server) in persisted.chat_servers {
            if known(&server) {
                state.chat_servers.insert(session, server);
            }
        }
        state
    }

    /// Bind the shell's saved servers, keeping the configured fallback when
    /// no server is saved.
    pub fn from_servers(servers: &[ServerConfig]) -> Self {
        let saved: Vec<_> = servers
            .iter()
            .map(Environment::from_server_config)
            .collect();
        Self::new(PersistedEnvironmentState {
            environments: saved,
            ..Default::default()
        })
    }

    pub fn env_url(&self, env_id: &str) -> Option<String> {
        self.environments
            .iter()
            .find(|env| env.id == env_id)
            .map(|env| env.url.clone())
    }

    pub fn environment_rows(&self) -> Vec<EnvironmentRow> {
        self.environments
            .iter()
            .map(|env| EnvironmentRow {
                id: env.id.clone(),
                name: env.name.clone(),
                url: env.url.clone(),
                probe_state: self
                    .probes
                    .get(&env.id)
                    .copied()
                    .unwrap_or(ProbeState::Unknown),
            })
            .collect()
    }

    pub fn set_probe(&mut self, env_id: &str, status: ServerStatus) -> bool {
        let next = probe_state_for(status);
        let changed = self.probes.get(env_id) != Some(&next);
        if changed {
            self.probes.insert(env_id.to_owned(), next);
        }
        changed
    }

    pub fn sync_probe(&mut self, env_id: &str) {
        let status = console_core::connections::shared().status(env_id);
        if status != ServerStatus::Unknown {
            self.set_probe(env_id, status);
        }
    }

    /// The coarse status of every unreachable server: these are the ids whose
    /// list should be retried after reconnecting.
    pub fn retry_unreachable(&mut self) -> Vec<String> {
        let failed: Vec<String> = self
            .environment_rows()
            .into_iter()
            .filter(|row| row.probe_state == ProbeState::Failed)
            .map(|row| row.id)
            .collect();
        for id in &failed {
            self.probes.insert(id.clone(), ProbeState::Probing);
            self.answered.remove(id);
            console_core::connections::shared().begin_reconnect(id);
        }
        failed
    }

    pub fn reconnect_after_inactivity(&mut self) -> Vec<String> {
        let ids: Vec<String> = self.environments.iter().map(|env| env.id.clone()).collect();
        for id in &ids {
            console_core::connections::shared().begin_reconnect(id);
            self.sync_probe(id);
        }
        ids
    }

    /// The server surfaces without a chat of their own start on. Pending
    /// servers keep their place rather than being treated as offline.
    pub fn starting_server_id(&self, status_of: impl Fn(&str) -> ServerStatus) -> Option<String> {
        let choices: Vec<_> = self
            .environments
            .iter()
            .map(|env| {
                let status = status_of(&env.id);
                console_core::ServerChoice {
                    id: &env.id,
                    online: matches!(status, ServerStatus::Online | ServerStatus::Unauthorized),
                    pending: matches!(
                        status,
                        ServerStatus::Unknown | ServerStatus::Probing | ServerStatus::Reconnecting
                    ),
                    is_local: env.id == "default-local",
                }
            })
            .collect();
        console_core::starting_server(
            &choices,
            self.selected_server_id.as_deref(),
            self.sidebar_filter.as_deref(),
            self.last_chat_server_id.as_deref(),
        )
        .map(str::to_owned)
    }

    pub fn status_of(&self) -> impl Fn(&str) -> ServerStatus {
        |id: &str| console_core::connections::shared().status(id)
    }

    /// The settings pages honour the user's pick even when it is offline.
    pub fn settings_server_id(&self, status_of: impl Fn(&str) -> ServerStatus) -> Option<String> {
        self.selected_server_id
            .clone()
            .filter(|id| self.environments.iter().any(|env| &env.id == id))
            .or_else(|| self.starting_server_id(status_of))
    }

    pub fn add_environment(&mut self, name: String, url: String, id: String) {
        self.environments.push(Environment::new(id, name, url));
    }

    /// Returns whether the address changed, so the caller can rebuild that
    /// server's client and drop its cached cursors.
    pub fn update_environment(&mut self, env_id: &str, name: String, url: String) -> bool {
        let Some(env) = self.environments.iter_mut().find(|env| env.id == env_id) else {
            return false;
        };
        env.name = name;
        let changed = env.url != url;
        if changed {
            env.url = url;
            self.sessions.remove(env_id);
            self.projects.remove(env_id);
            self.cursors.remove(env_id);
        }
        changed
    }

    /// Returns the sessions owned by the removed server, so their tabs can be
    /// closed by the caller.
    pub fn remove_environment(&mut self, env_id: &str) -> Vec<String> {
        let owned = self
            .sessions
            .get(env_id)
            .map(|sessions| sessions.iter().map(|session| session.id.clone()).collect())
            .unwrap_or_default();
        self.environments.retain(|env| env.id != env_id);
        self.probes.remove(env_id);
        self.answered.remove(env_id);
        self.sessions.remove(env_id);
        self.projects.remove(env_id);
        self.chat_servers.retain(|_, server| server != env_id);
        if self.selected_server_id.as_deref() == Some(env_id) {
            self.selected_server_id = None;
        }
        if self.last_chat_server_id.as_deref() == Some(env_id) {
            self.last_chat_server_id = None;
        }
        if self.sidebar_filter.as_deref() == Some(env_id) {
            self.sidebar_filter = None;
        }
        owned
    }

    /// Which server owns a chat. Live lists win over saved hints so a stale
    /// hint cannot outlive the truth; environment order makes it deterministic.
    pub fn env_id_for_session(&self, session_id: &str) -> Option<String> {
        self.environments
            .iter()
            .find(|env| {
                self.sessions
                    .get(&env.id)
                    .is_some_and(|sessions| sessions.iter().any(|s| s.id == session_id))
            })
            .map(|env| env.id.clone())
            .or_else(|| {
                self.chat_servers
                    .get(session_id)
                    .filter(|id| self.environments.iter().any(|env| &env.id == *id))
                    .cloned()
            })
    }

    pub fn record_chat_server(&mut self, session_id: &str, server_id: &str) {
        if self.chat_servers.get(session_id).map(String::as_str) == Some(server_id) {
            return;
        }
        self.chat_servers
            .insert(session_id.to_owned(), server_id.to_owned());
    }

    pub fn note_last_chat_server(&mut self, server_id: &str) {
        if self.last_chat_server_id.as_deref() != Some(server_id) {
            self.last_chat_server_id = Some(server_id.to_owned());
        }
    }

    pub fn known_chat_servers(&self) -> HashMap<String, String> {
        let mut owners: HashMap<String, String> = self
            .environments
            .iter()
            .filter_map(|env| self.sessions.get(&env.id).map(|list| (env, list)))
            .flat_map(|(env, list)| list.iter().map(move |s| (s.id.clone(), env.id.clone())))
            .collect();
        for (session, server) in &self.chat_servers {
            owners
                .entry(session.clone())
                .or_insert_with(|| server.clone());
        }
        owners
    }

    pub fn servers_still_unanswered(&self) -> bool {
        self.environments
            .iter()
            .any(|env| !self.answered.contains(&env.id))
    }

    pub fn add_session(&mut self, server_id: &str, session: SessionListItem) {
        self.record_chat_server(&session.id, server_id);
        self.note_last_chat_server(server_id);
        self.sessions
            .entry(server_id.to_owned())
            .or_default()
            .insert(0, session);
    }

    pub fn add_project(&mut self, server_id: &str, project: ProjectInfo) {
        self.projects
            .entry(server_id.to_owned())
            .or_default()
            .push(project);
    }

    pub fn sessions(&self) -> impl Iterator<Item = &SessionListItem> {
        self.environments
            .iter()
            .filter_map(|env| self.sessions.get(&env.id))
            .flat_map(|list| list.iter())
    }

    pub fn projects(&self) -> impl Iterator<Item = &ProjectInfo> {
        self.environments
            .iter()
            .filter_map(|env| self.projects.get(&env.id))
            .flat_map(|list| list.iter())
    }

    pub fn find_session(&self, id: &str) -> Option<&SessionListItem> {
        self.sessions().find(|session| session.id == id)
    }

    /// Every chat id once, in server order.
    pub fn all_sessions(&self) -> Vec<SessionListItem> {
        let mut seen = HashSet::new();
        self.sessions()
            .filter(|session| seen.insert(session.id.clone()))
            .cloned()
            .collect()
    }

    pub fn all_projects(&self) -> Vec<ProjectInfo> {
        let mut seen = HashSet::new();
        self.projects()
            .filter(|project| seen.insert(project.id.clone()))
            .cloned()
            .collect()
    }

    pub fn projects_of_server(&self, server_id: Option<&str>) -> Vec<ProjectInfo> {
        match server_id.and_then(|id| self.projects.get(id)) {
            Some(projects) => projects.clone(),
            None => self.all_projects(),
        }
    }

    /// The first server that holds a project.
    pub fn server_for_project(&self, project_id: &str) -> Option<String> {
        self.environments.iter().find_map(|env| {
            self.projects
                .get(&env.id)
                .is_some_and(|list| list.iter().any(|p| p.id == project_id))
                .then(|| env.id.clone())
        })
    }

    /// A project group spanning several servers: the server with the newest
    /// chat in that repository, else the first server that holds it.
    pub fn group_target(&self, group_project_id: &str) -> Option<(String, String)> {
        let group = self.projects().find(|p| p.id == group_project_id)?;
        if group.project_key.is_empty() {
            return None;
        }
        let members: Vec<(&String, &ProjectInfo)> = self
            .environments
            .iter()
            .filter_map(|env| self.projects.get(&env.id).map(|list| (env, list)))
            .flat_map(|(env, list)| list.iter().map(move |p| (&env.id, p)))
            .filter(|(_, p)| p.project_key == group.project_key)
            .collect();
        if members.len() < 2 {
            return None;
        }
        let newest = members
            .iter()
            .filter_map(|(server, project)| {
                self.sessions
                    .get(*server)
                    .into_iter()
                    .flatten()
                    .filter(|session| project.matches_session(session))
                    .map(|session| session.sort_timestamp())
                    .max()
                    .map(|at| (at, (*server).clone(), project.id.clone()))
            })
            .max_by_key(|(at, _, _)| *at);
        match newest {
            Some((_, server, project)) => Some((server, project)),
            None => members
                .first()
                .map(|(server, project)| ((*server).clone(), project.id.clone())),
        }
    }

    /// Merge all servers' lists for one sidebar, optionally showing one.
    pub fn merged_lists(&self, filter: Option<&str>) -> MergedLists {
        let empty_sessions: [SessionListItem; 0] = [];
        let empty_projects: [ProjectInfo; 0] = [];
        let lists: Vec<_> = self
            .environments
            .iter()
            .map(|env| ServerLists {
                id: &env.id,
                name: &env.name,
                sessions: self
                    .sessions
                    .get(&env.id)
                    .map_or(&empty_sessions[..], |l| l.as_slice()),
                projects: self
                    .projects
                    .get(&env.id)
                    .map_or(&empty_projects[..], |l| l.as_slice()),
            })
            .collect();
        console_core::merge_server_lists(&lists, filter)
    }

    /// Apply a list response; returns whether any visible state changed.
    pub fn apply_load(&mut self, load: ServerLoad) -> bool {
        if self.env_url(&load.env_id).is_none() {
            return false;
        }
        let mut changed = false;
        self.answered.insert(load.env_id.clone());
        if let Some(seq) = load.seq {
            self.cursors.insert(load.env_id.clone(), seq);
        }
        if self.sessions.get(&load.env_id).map(Vec::as_slice) != Some(load.sessions.as_slice()) {
            self.sessions.insert(load.env_id.clone(), load.sessions);
            changed = true;
        }
        if self.projects.get(&load.env_id).map(Vec::as_slice) != Some(load.projects.as_slice()) {
            self.projects.insert(load.env_id, load.projects);
            changed = true;
        }
        changed
    }

    pub fn forget_session(&mut self, env_id: &str, session_id: &str) -> bool {
        let removed = self.chat_servers.remove(session_id).is_some();
        self.sessions.entry(env_id.to_owned()).and_modify(|list| {
            list.retain(|session| session.id != session_id);
        });
        removed
    }
}

impl From<&ServerConfig> for Environment {
    fn from(server: &ServerConfig) -> Self {
        Environment::from_server_config(server)
    }
}

/// Build a client bound to one server. The shared manager keeps clients from
/// being repointed at a different server.
pub async fn client_for_env(env_id: &str, url: &str, token: Option<String>) -> ConsoleClient {
    console_core::connections::shared()
        .upsert(env_id, url, token)
        .await
}

pub fn client_for_id(env_id: &str) -> Option<ConsoleClient> {
    console_core::connections::shared().get(env_id)
}

/// Fetch both lists from one server in a single client.
pub async fn load_lists(client: &ConsoleClient, env_id: &str) -> Result<ServerLoad, String> {
    let (sessions, seq) = client
        .sessions
        .list_with_cursor(None, None, None)
        .await
        .map_err(|error| error.to_string())?;
    let projects = client
        .projects
        .list()
        .await
        .map_err(|error| error.to_string())?;
    Ok(ServerLoad {
        env_id: env_id.to_owned(),
        sessions,
        seq,
        projects,
    })
}

/// Load the settings-facing catalog for one server.
pub async fn load_settings(client: &ConsoleClient) -> Result<ConsoleSettings, String> {
    client
        .settings
        .get()
        .await
        .map_err(|error| error.to_string())
}
