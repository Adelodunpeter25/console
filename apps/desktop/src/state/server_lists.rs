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
