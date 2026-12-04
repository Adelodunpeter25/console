//! Every server's chats and projects side by side, merged for one list.

use std::collections::{HashMap, HashSet};

use super::project::{ProjectInfo, ProjectInfoExt};
use super::session::SessionListItem;

/// One server's lists, borrowed.
pub struct ServerLists<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub sessions: &'a [SessionListItem],
    pub projects: &'a [ProjectInfo],
}

#[derive(Debug, Default)]
pub struct MergedLists {
    pub sessions: Vec<SessionListItem>,
    pub projects: Vec<ProjectInfo>,
    /// Server name per chat id; empty when only one server is saved.
    pub host_by_session: HashMap<String, String>,
}

/// Order follows `servers`. A repeated chat or project id keeps its first copy.
/// `filter` narrows to one server and only applies with more than one saved.
///
/// The same repository on two servers is one project: projects that share a
/// non-empty `project_key` collapse into the first one seen, and the chats of
/// the others are listed under it. A key only joins projects when it is unique
/// within its own server; if one server holds two projects with the same key,
/// those stay as they are rather than being merged by accident. A server that
/// sends no key joins nothing. Only the copies returned here are changed, so a
/// chat's own header, and with it the server every action goes to, is untouched.
pub fn merge_server_lists(servers: &[ServerLists<'_>], filter: Option<&str>) -> MergedLists {
    let multi = servers.len() > 1;
    let visible: Vec<&ServerLists<'_>> = servers
        .iter()
        .filter(|server| !(multi && filter.is_some_and(|id| id != server.id)))
        .collect();
    let canonical = canonical_projects(&visible);

    let mut out = MergedLists::default();
    let mut seen_sessions = HashSet::new();
    let mut seen_projects = HashSet::new();
    for server in &visible {
        for session in server.sessions {
            if !seen_sessions.insert(session.id.as_str()) {
                continue;
            }
            let mut shown = session.clone();
            if let Some(own) = server
                .projects
                .iter()
                .find(|project| project.matches_session(session))
                && let Some(joined) = canonical.get(&(server.id, own.id.as_str()))
            {
                shown.project_id = Some((*joined).to_string());
            }
            out.sessions.push(shown);
            if multi {
                out.host_by_session
                    .insert(session.id.clone(), server.name.to_string());
            }
        }
        for project in server.projects {
            let joined_elsewhere = canonical
                .get(&(server.id, project.id.as_str()))
                .is_some_and(|id| *id != project.id);
            if !joined_elsewhere && seen_projects.insert(project.id.as_str()) {
                out.projects.push(project.clone());
            }
        }
    }
    out
}

/// (server id, project id) -> the id of the project it joins, for projects that
/// share a usable key. The first project seen with a key is the one the rest
/// join, and maps to itself.
fn canonical_projects<'a>(
    servers: &[&ServerLists<'a>],
) -> HashMap<(&'a str, &'a str), &'a str> {
    let mut uses_in_server: HashMap<(&str, &str), usize> = HashMap::new();
    for server in servers {
        for project in server.projects {
            if !project.project_key.is_empty() {
                *uses_in_server
                    .entry((server.id, project.project_key.as_str()))
                    .or_default() += 1;
            }
        }
    }
    let mut first_for_key: HashMap<&str, &str> = HashMap::new();
    let mut joined = HashMap::new();
    for server in servers {
        for project in server.projects {
            let key = project.project_key.as_str();
            if key.is_empty() || uses_in_server[&(server.id, key)] != 1 {
                continue;
            }
            let target = *first_for_key.entry(key).or_insert(project.id.as_str());
            joined.insert((server.id, project.id.as_str()), target);
        }
    }
    joined
}