//! Every server's chats and projects, held side by side keyed by server id.
//! There is no live copy: readers go through these accessors and writers name
//! the server they change.

use std::rc::Rc;

use console_core::{ProjectInfo, SessionHeader};

use super::ConsoleDesktopApp;
use super::types::{rc_slice_edit, rc_slice_update};

impl ConsoleDesktopApp {
    pub(crate) fn sessions_iter(&self) -> impl Iterator<Item = &SessionHeader> {
        self.sessions_by_env.values().flat_map(|list| list.iter())
    }

    pub(crate) fn projects_iter(&self) -> impl Iterator<Item = &ProjectInfo> {
        self.projects_by_env.values().flat_map(|list| list.iter())
    }

    pub(crate) fn find_session(&self, id: &str) -> Option<&SessionHeader> {
        self.sessions_iter().find(|s| s.id == id)
    }

    /// The client of the server that owns a chat. A chat no list holds yet
    /// falls back to the server in front.
    pub(crate) fn client_for_session(&self, session_id: &str) -> console_core::ConsoleClient {
        self.env_id_for_session(session_id)
            .and_then(|id| console_core::connections::shared().get(&id))
            .unwrap_or_else(|| self.client.clone())
    }

    /// The server that lists a project.
    pub(crate) fn server_id_for_project(&self, project_id: &str) -> Option<String> {
        self.projects_by_env
            .iter()
            .find(|(_, list)| list.iter().any(|p| p.id == project_id))
            .map(|(id, _)| id.clone())
    }

    /// List a chat under the server that created it, so its client, desk key and
    /// sidebar row name that server from the first frame.
    pub(crate) fn add_session_to_server(&mut self, server_id: Option<&str>, session: SessionHeader) {
        match server_id {
            Some(id) => {
                self.session_env_hint
                    .insert(session.id.clone(), id.to_string());
                self.last_chat_server_id = Some(id.to_string());
                rc_slice_edit(
                    self.sessions_by_env
                        .entry(id.to_string())
                        .or_insert_with(|| Rc::from([])),
                    |v| v.insert(0, session),
                );
            }
            None => self.edit_active_sessions(|v| v.insert(0, session)),
        }
    }

    /// The client of the server that owns a project.
    pub(crate) fn client_for_project(&self, project_id: &str) -> console_core::ConsoleClient {
        self.projects_by_env
            .iter()
            .find(|(_, list)| list.iter().any(|p| p.id == project_id))
            .map(|(id, _)| self.client_for_server(id))
            .unwrap_or_else(|| self.client.clone())
    }

    /// The client for what a pane shows: its chat's server, else its project's.
    pub(crate) fn client_for_pane(&self, pane_id: &str) -> console_core::ConsoleClient {
        if let Some(session_id) = self.active_session_for_pane(pane_id) {
            return self.client_for_session(&session_id);
        }
        match self.pane_real_project_id(pane_id) {
            Some(project_id) => self.client_for_project(&project_id),
            None => self.client.clone(),
        }
    }

    /// The client for the desk in front: the active pane's.
    pub(crate) fn client_for_desk(&self) -> console_core::ConsoleClient {
        match self.active_pane_id.as_deref() {
            Some(pane_id) => self.client_for_pane(pane_id),
            None => self.client.clone(),
        }
    }

    /// The server a surface with no chat of its own starts on.
    pub(crate) fn starting_server_id(&self) -> Option<String> {
        let connections = console_core::connections::shared();
        let choices: Vec<console_core::ServerChoice> = self
            .environments
            .iter()
            .map(|env| console_core::ServerChoice {
                id: &env.id,
                online: matches!(
                    connections.status(&env.id),
                    console_core::ServerStatus::Online | console_core::ServerStatus::Unauthorized
                ),
                is_local: env.id == "default-local",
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
        self.starting_server_id()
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

    /// The client of the server a settings page shows.
    pub(crate) fn client_for_selected_server(&self) -> console_core::ConsoleClient {
        match self.starting_server_id() {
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

    /// The chats of the server the app's client is bound to.
    pub(crate) fn active_sessions(&self) -> Rc<[SessionHeader]> {
        self.active_env_id
            .as_ref()
            .and_then(|id| self.sessions_by_env.get(id))
            .cloned()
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

    pub(crate) fn active_projects(&self) -> Rc<[ProjectInfo]> {
        self.active_env_id
            .as_ref()
            .and_then(|id| self.projects_by_env.get(id))
            .cloned()
            .unwrap_or_else(|| Rc::from([]))
    }

    /// Apply `f` to every server's list; it finds its chat by id and leaves
    /// the others alone.
    pub(crate) fn update_sessions<R>(
        &mut self,
        mut f: impl FnMut(&mut [SessionHeader]) -> R,
    ) -> Vec<R> {
        self.sessions_by_env
            .values_mut()
            .map(|list| rc_slice_update(list, &mut f))
            .collect()
    }

    /// Apply `f` to every server's list as a whole (for example, drop a chat by id).
    pub(crate) fn edit_all_sessions(&mut self, mut f: impl FnMut(&mut Vec<SessionHeader>)) {
        for list in self.sessions_by_env.values_mut() {
            rc_slice_edit(list, &mut f);
        }
    }

    pub(crate) fn edit_active_sessions(&mut self, f: impl FnOnce(&mut Vec<SessionHeader>)) {
        let Some(id) = self.active_env_id.clone() else {
            return;
        };
        rc_slice_edit(self.sessions_by_env.entry(id).or_insert_with(|| Rc::from([])), f);
    }

    pub(crate) fn edit_active_projects(&mut self, f: impl FnOnce(&mut Vec<ProjectInfo>)) {
        let Some(id) = self.active_env_id.clone() else {
            return;
        };
        rc_slice_edit(self.projects_by_env.entry(id).or_insert_with(|| Rc::from([])), f);
    }
}
