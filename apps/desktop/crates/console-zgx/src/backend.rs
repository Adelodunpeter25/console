use console_core::{ConsoleClient, CreateSessionDto};

use crate::server_config::ServerConfig;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSession {
    pub server: String,
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub provider: String,
    pub status: String,
    pub unread: bool,
    pub pinned: bool,
    pub settled: bool,
    pub updated_at: i64,
}

impl RemoteSession {
    pub fn project(&self) -> String {
        std::path::Path::new(&self.cwd)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&self.cwd)
            .to_owned()
    }

    pub fn display_title(&self) -> String {
        if self.title.trim().is_empty() {
            "Generating title…".into()
        } else {
            self.title.clone()
        }
    }
}

/// One client per configured server, with its own device token. Session rows
/// stay attached to the server that returned them; no voting or merging by id.
pub async fn load_sessions(servers: Vec<ServerConfig>) -> (Vec<RemoteSession>, Vec<String>) {
    let mut sessions = Vec::new();
    let mut errors = Vec::new();

    for server in servers {
        let client =
            ConsoleClient::new_with_auth(Some(server.url.clone()), Some(server.token.clone()));
        match client.sessions.list(None, None).await {
            Ok(rows) => {
                for row in rows {
                    let provider = client
                        .sessions
                        .header(&row.id)
                        .await
                        .map(|header| header.provider)
                        .unwrap_or_default();
                    sessions.push(RemoteSession {
                        server: server.name.clone(),
                        id: row.id,
                        title: row.title,
                        cwd: row.cwd,
                        provider,
                        status: if row.row_status.is_empty() {
                            row.status
                        } else {
                            row.row_status
                        },
                        unread: row.unread,
                        pinned: row.pinned_at.is_some(),
                        settled: row.settled_at.is_some(),
                        updated_at: row.updated_at,
                    });
                }
            }
            Err(error) => errors.push(format!("{}: {error}", server.name)),
        }
    }

    sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    (sessions, errors)
}

pub async fn create_session(server: &ServerConfig) -> Result<(), String> {
    let client = ConsoleClient::new_with_auth(Some(server.url.clone()), Some(server.token.clone()));
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|path| path.to_str().map(str::to_owned));
    client
        .sessions
        .create(CreateSessionDto {
            cwd,
            project_id: None,
            model_id: None,
            provider: None,
            title: Some("New session".into()),
            approval_mode: None,
            thinking_level: None,
            worktree: None,
        })
        .await
        .map(|_| ())
        .map_err(|error| format!("{}: {error}", server.name))
}
