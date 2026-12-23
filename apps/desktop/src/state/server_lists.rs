//! Every server's chats and projects, held side by side keyed by server id.
//! There is no live copy: readers go through these accessors and writers name
//! the server they change.

use std::rc::Rc;

use console_core::{ProjectInfo, ProjectInfoExt, SessionHeaderExt, SessionListItem};

use super::ConsoleDesktopApp;
use super::types::{rc_slice_edit, rc_slice_update};

impl ConsoleDesktopApp {
    pub(crate) fn sessions_iter(&self) -> impl Iterator<Item = &SessionListItem> {
        self.sessions_by_env.values().flat_map(|list| list.iter())
    }

    pub(crate) fn projects_iter(&self) -> impl Iterator<Item = &ProjectInfo> {
        self.projects_by_env.values().flat_map(|list| list.iter())
    }

    pub(crate) fn find_session(&self, id: &str) -> Option<&SessionListItem> {
        self.sessions_iter().find(|s| s.id == id)
    }

    /// The server of the chat the workspace on screen belongs to, else the
    /// starting server. Computer and Devices tabs only open with a chat, so for
    /// them this is always that chat's server.
    pub(crate) fn desk_server_id(&self) -> Option<String> {
        self.workspace_chat()
            .and_then(|(_, session_id)| self.env_id_for_session(session_id))
            .or_else(|| {
                self.selected_project_id
                    .as_deref()
                    .and_then(console_core::server_id_of_workspace_key)
                    .map(str::to_owned)
            })
            .or_else(|| self.starting_server_id())
    }

    /// The client a draft is stored through. A chat's draft lives on its own
    /// server. The floating composer's draft belongs to no chat yet, so it lives
    /// on the starting server (the one a new chat starts on), the same on every
    /// device. Returns `None` for a chat not on any known server: writing its
    /// draft through the front server would leave a tombstone there that keeps
    /// re-adding a pencil after the chat is cleared.
    pub(crate) fn client_for_draft_key(&self, key: &str) -> Option<console_core::ConsoleClient> {
        if key == super::floating_composer::FLOATING_KEY {
            return Some(match self.starting_server_id() {
                Some(id) => self.client_for_server(&id),
                None => self.client.clone(),
            });
        }
        self.env_id_for_session(key)
            .and_then(|id| console_core::connections::shared().get(&id))
    }

    /// The client of the server that owns a chat, or `None` while nothing says
    /// which server that is. Callers must not fall back to "the server in front":
    /// a restored chat whose own server has not listed it yet would be fetched
    /// from a different server, which answers 404 and leaves a blank transcript.
    /// Wait for the owner instead (see `pending_chat_loads`).
    pub(crate) fn maybe_client_for_session(
        &self,
        session_id: &str,
    ) -> Option<console_core::ConsoleClient> {
        self.env_id_for_session(session_id)
            .and_then(|id| console_core::connections::shared().get(&id))
    }

    /// The client of the server that owns a chat. Only for callers that act on a
    /// chat already on screen, whose header supplied its server; a chat with no
    /// known server falls back to the server in front.
    pub(crate) fn client_for_session(&self, session_id: &str) -> console_core::ConsoleClient {
        self.maybe_client_for_session(session_id)
            .unwrap_or_else(|| self.fallback_client())
    }

    /// The client for anything no server claims. `self.client` is a placeholder
    /// with no address or token, so a request through it never reaches a server.
    fn fallback_client(&self) -> console_core::ConsoleClient {
        match self.starting_server_id() {
            Some(id) => console_core::connections::shared()
                .get(&id)
                .unwrap_or_else(|| self.client.clone()),
            None => self.client.clone(),
        }
    }

    /// Remember the server of the chat the user just opened or created, and save
    /// it so the next launch starts there. Written only when it changes.
    pub(crate) fn note_last_chat_server(&mut self, server_id: &str) {
        if self.last_chat_server_id.as_deref() == Some(server_id) {
            return;
        }
        self.last_chat_server_id = Some(server_id.to_string());
        self.save_persisted_environments();
    }

    /// Where a new chat started from a project group should go. A group that
    /// joins one repository across servers is named by the first server's project
    /// id; the target is the server of the group's most recent chat and that
    /// server's own project for the same repository.
    pub(crate) fn group_target(&self, group_project_id: &str) -> Option<(String, String)> {
        let group = self
            .projects_by_env
            .values()
            .flat_map(|list| list.iter())
            .find(|p| p.id == group_project_id)?;
        if group.project_key.is_empty() {
            return None;
        }
        // The group's projects: every server's project sharing the key.
        let members: Vec<(&String, &ProjectInfo)> = self
            .projects_by_env
            .iter()
            .flat_map(|(server, list)| list.iter().map(move |p| (server, p)))
            .filter(|(_, p)| p.project_key == group.project_key)
            .collect();
        if members.len() < 2 {
            return None;
        }
        let newest = members
            .iter()
            .filter_map(|(server, project)| {
                self.sessions_by_env
                    .get(*server)
                    .into_iter()
                    .flat_map(|list| list.iter())
                    .filter(|s| project.matches_session(s))
                    .map(|s| s.sort_timestamp())
                    .max()
                    .map(|at| (at, (*server).clone(), project.id.clone()))
            })
            .max_by_key(|(at, _, _)| *at);
        match newest {
            Some((_, server, project)) => Some((server, project)),
            // No chat yet anywhere: the first server that holds the project.
            None => members
                .first()
                .map(|(server, project)| ((*server).clone(), project.id.clone())),
        }
    }

    /// List a chat under the server that created it, so its client, desk key and
    /// sidebar row name that server from the first frame.
    pub(crate) fn add_session_to_server(
        &mut self,
        server_id: Option<&str>,
        session: SessionListItem,
    ) {
        match server_id {
            Some(id) => {
                self.record_chat_server(&session.id, id);
                self.note_last_chat_server(id);
                rc_slice_edit(
                    self.sessions_by_env
                        .entry(id.to_string())
                        .or_insert_with(|| Rc::from([])),
                    |v| v.insert(0, session),
                );
            }
            None => {
                if let Some(id) = self.starting_server_id() {
                    self.edit_server_sessions(&id, |v| v.insert(0, session));
                }
            }
        }
    }

    /// The client of the server that owns a project.
    pub(crate) fn client_for_project(&self, project_id: &str) -> console_core::ConsoleClient {
        self.projects_by_env
            .iter()
            .find(|(_, list)| list.iter().any(|p| p.id == project_id))
            .map(|(id, _)| self.client_for_server(id))
            .unwrap_or_else(|| self.fallback_client())
    }

    /// The client for what a pane shows: its chat's server, else its project's.
    pub(crate) fn client_for_pane(&self, pane_id: &str) -> console_core::ConsoleClient {
        if let Some(session_id) = self.active_session_for_pane(pane_id) {
            return self.client_for_session(&session_id);
        }
        match self.pane_real_project_id(pane_id) {
            Some(project_id) => self.client_for_project(&project_id),
            // A split beside a chat with no project belongs to that chat's server.
            None => match self.workspace_chat() {
                Some((_, session_id)) => self.client_for_session(session_id),
                None => self.fallback_client(),
            },
        }
    }

    /// The client for the desk in front: the active pane's.
    pub(crate) fn client_for_desk(&self) -> console_core::ConsoleClient {
        match self.active_pane_id.as_deref() {
            Some(pane_id) => self.client_for_pane(pane_id),
            None => self.fallback_client(),
        }
    }

    /// The server a surface with no chat of its own starts on.
    pub(crate) fn starting_server_id(&self) -> Option<String> {
        let connections = console_core::connections::shared();
        let choices: Vec<console_core::ServerChoice> = self
            .environments
            .iter()
            .map(|env| {
                let status = connections.status(&env.id);
                console_core::ServerChoice {
                    id: &env.id,
                    online: matches!(
                        status,
                        console_core::ServerStatus::Online
                            | console_core::ServerStatus::Unauthorized
                    ),
                    // Nothing has been probed yet on the first frame, and a
                    // reconnect is not a failure: neither rules a server out.
                    pending: matches!(
                        status,
                        console_core::ServerStatus::Unknown
                            | console_core::ServerStatus::Probing
                            | console_core::ServerStatus::Reconnecting
                    ),
                    is_local: env.id == "default-local",
                }
            })
            .collect();
        console_core::starting_server(
            &choices,
            self.selected_server_id.as_deref(),
            self.sidebar_env_filter.as_deref(),
            self.last_chat_server_id.as_deref(),
        )
        .map(str::to_owned)
    }

    /// The server a new project is added to: the floating composer's server
    /// while the card is open (it asked for the browser), else the Settings pick.
    pub(crate) fn add_project_server_id(&self) -> Option<String> {
        if self.floating_composer.open
            && let Some(id) = self.floating_composer.server_id.clone()
        {
            return Some(id);
        }
        self.settings_server_id()
    }

    /// Record a project under one server.
    pub(crate) fn add_project_to_server(&mut self, server_id: &str, project: ProjectInfo) {
        rc_slice_edit(
            self.projects_by_env
                .entry(server_id.to_string())
                .or_insert_with(|| Rc::from([])),
            |v| v.push(project),
        );
    }

    /// True while the settings pages still show `server`. A loader started for one
    /// server checks this before applying its reply, so a slow answer from a
    /// server the user has since left cannot overwrite the new server's page.
    pub(crate) fn settings_still_shows(&self, server: &Option<String>) -> bool {
        &self.settings_server_id() == server
    }

    /// The server the settings pages show: the user's pick while it is still
    /// saved, even when it is offline (the pages then say so instead of quietly
    /// showing another server), else the starting server.
    pub(crate) fn settings_server_id(&self) -> Option<String> {
        self.selected_server_id
            .clone()
            .filter(|id| self.environments.iter().any(|env| &env.id == id))
            .or_else(|| self.starting_server_id())
    }

    /// The client of the server a settings page shows.
    pub(crate) fn client_for_selected_server(&self) -> console_core::ConsoleClient {
        match self.settings_server_id() {
            Some(id) => self.client_for_server(&id),
            None => self.client.clone(),
        }
    }

    /// The client of one server, by id.
    pub(crate) fn client_for_server(&self, server_id: &str) -> console_core::ConsoleClient {
        console_core::connections::shared()
            .get(server_id)
            .unwrap_or_else(|| self.client.clone())
    }

    /// Qualify a desk key with the server that owns the chat, so two servers
    /// can never share a desk. A chat no list holds yet stays unqualified.
    pub(crate) fn qualify_desk_key(&self, session_id: &str, key: String) -> String {
        match self.env_id_for_session(session_id) {
            Some(server) => console_core::server_workspace_key(&server, &key),
            None => key,
        }
    }

    /// Every server's chats, in server order, a repeated id kept once.
    pub(crate) fn all_sessions(&self) -> Rc<[SessionListItem]> {
        let mut seen = std::collections::HashSet::new();
        let merged: Vec<SessionListItem> = self
            .environments
            .iter()
            .filter_map(|env| self.sessions_by_env.get(&env.id))
            .flat_map(|list| list.iter())
            .filter(|s| seen.insert(s.id.clone()))
            .cloned()
            .collect();
        Rc::from(merged)
    }

    /// The projects of the server a pane's chat lives on. The docked composer
    /// only ever works inside an existing chat, so its project picker offers that
    /// chat's server's projects and never another server's.
    pub(crate) fn projects_of_pane_server(&self, pane_id: &str) -> Rc<[ProjectInfo]> {
        self.active_session_for_pane(pane_id)
            .and_then(|id| self.env_id_for_session(&id))
            .and_then(|server| self.projects_by_env.get(&server).cloned())
            .unwrap_or_else(|| self.all_projects())
    }

    /// The projects of the server the settings pages show.
    pub(crate) fn projects_of_settings_server(&self) -> Rc<[ProjectInfo]> {
        self.settings_server_id()
            .and_then(|server| self.projects_by_env.get(&server).cloned())
            .unwrap_or_else(|| Rc::from([]))
    }

    /// Every server's projects, for a picker that spans servers: choosing a
    /// project there also chooses the server the chat is created on.
    pub(crate) fn all_projects(&self) -> Rc<[ProjectInfo]> {
        let mut seen = std::collections::HashSet::new();
        let merged: Vec<ProjectInfo> = self
            .environments
            .iter()
            .filter_map(|env| self.projects_by_env.get(&env.id))
            .flat_map(|list| list.iter())
            .filter(|p| seen.insert(p.id.clone()))
            .cloned()
            .collect();
        Rc::from(merged)
    }

    /// Apply `f` to every server's list; it finds its chat by id and leaves
    /// the others alone.
    pub(crate) fn update_sessions<R>(
        &mut self,
        mut f: impl FnMut(&mut [SessionListItem]) -> R,
    ) -> Vec<R> {
        self.sessions_by_env
            .values_mut()
            .map(|list| rc_slice_update(list, &mut f))
            .collect()
    }

    /// Apply `f` to every server's list as a whole (for example, drop a chat by id).
    pub(crate) fn edit_all_sessions(&mut self, mut f: impl FnMut(&mut Vec<SessionListItem>)) {
        for list in self.sessions_by_env.values_mut() {
            rc_slice_edit(list, &mut f);
        }
    }

    /// Edit one server's chat list.
    pub(crate) fn edit_server_sessions(
        &mut self,
        server_id: &str,
        f: impl FnOnce(&mut Vec<SessionListItem>),
    ) {
        rc_slice_edit(
            self.sessions_by_env
                .entry(server_id.to_string())
                .or_insert_with(|| Rc::from([])),
            f,
        );
    }
}
