use console_core::ProjectInfo;

use super::sessions::client;
use crate::server_config::ServerConfig;

pub async fn load(servers: &[ServerConfig]) -> (Vec<ProjectInfo>, Vec<String>) {
    let mut projects = Vec::new();
    let mut errors = Vec::new();

    for server in servers {
        match client(server).projects.list().await {
            Ok(rows) => projects.extend(rows),
            Err(error) => errors.push(format!("{}: {error}", server.name)),
        }
    }

    projects.sort_by(|a, b| a.name.cmp(&b.name));
    (projects, errors)
}

pub fn path_for<'a>(projects: &'a [ProjectInfo], id: Option<&str>) -> Option<&'a str> {
    let id = id?;
    projects
        .iter()
        .find(|project| project.id == id)
        .map(|project| project.path.as_str())
}

pub fn id_for_cwd(projects: &[ProjectInfo], cwd: &str) -> Option<String> {
    projects
        .iter()
        .find(|project| project.path == cwd)
        .map(|project| project.id.clone())
}
