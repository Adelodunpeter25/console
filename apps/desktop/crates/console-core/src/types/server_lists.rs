//! Every server's chats and projects side by side, merged for one list.

use std::collections::{HashMap, HashSet};

use super::project::ProjectInfo;
use super::session::SessionHeader;

/// One server's lists, borrowed.
pub struct ServerLists<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub sessions: &'a [SessionHeader],
    pub projects: &'a [ProjectInfo],
}

#[derive(Debug, Default)]
pub struct MergedLists {
    pub sessions: Vec<SessionHeader>,
    pub projects: Vec<ProjectInfo>,
    /// Server name per chat id; empty when only one server is saved.
    pub host_by_session: HashMap<String, String>,
}

/// Order follows `servers`. A repeated chat or project id keeps its first copy.
/// `filter` narrows to one server and only applies with more than one saved.
pub fn merge_server_lists(servers: &[ServerLists<'_>], filter: Option<&str>) -> MergedLists {
    let multi = servers.len() > 1;
    let mut out = MergedLists::default();
    let mut seen_sessions = HashSet::new();
    let mut seen_projects = HashSet::new();
    for server in servers {
        if multi && filter.is_some_and(|id| id != server.id) {
            continue;
        }
        for session in server.sessions {
            if seen_sessions.insert(session.id.as_str()) {
                out.sessions.push(session.clone());
                if multi {
                    out.host_by_session
                        .insert(session.id.clone(), server.name.to_string());
                }
            }
        }
        for project in server.projects {
            if seen_projects.insert(project.id.as_str()) {
                out.projects.push(project.clone());
            }
        }
    }
    out
}
