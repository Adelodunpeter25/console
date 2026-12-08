use console_core::{ConsoleClient, CreateSessionDto, SessionListItem, UpdateSessionDto};

use crate::server_config::ServerConfig;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSession {
    pub server: String,
    pub row: SessionListItem,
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

pub fn client(server: &ServerConfig) -> ConsoleClient {
    ConsoleClient::new_with_auth(Some(server.url.clone()), Some(server.token.clone()))
}

pub async fn load(servers: &[ServerConfig]) -> (Vec<RemoteSession>, Vec<String>) {
    let mut sessions = Vec::new();
    let mut errors = Vec::new();

    for server in servers {
        let client = client(server);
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
                        row: row.clone(),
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

pub async fn create(server: &ServerConfig) -> Result<(), String> {
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|path| path.to_str().map(str::to_owned));
    client(server)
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

pub async fn set_pinned(server: &ServerConfig, id: &str, pinned: bool) -> Result<(), String> {
    client(server)
        .sessions
        .update(
            id,
            UpdateSessionDto {
                pinned: Some(pinned),
                ..Default::default()
            },
        )
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub async fn mark_read(server: &ServerConfig, id: &str) -> Result<(), String> {
    client(server)
        .sessions
        .mark_read(id)
        .await
        .map_err(|error| error.to_string())
}

pub async fn settle(server: &ServerConfig, id: &str) -> Result<(), String> {
    client(server)
        .sessions
        .settle(id)
        .await
        .map_err(|error| error.to_string())
}

pub async fn unsettle(server: &ServerConfig, id: &str) -> Result<(), String> {
    client(server)
        .sessions
        .unsettle(id)
        .await
        .map_err(|error| error.to_string())
}

pub async fn mark_unread(server: &ServerConfig, id: &str) -> Result<(), String> {
    client(server)
        .sessions
        .mark_unread(id)
        .await
        .map_err(|error| error.to_string())
}

pub async fn delete(server: &ServerConfig, id: &str) -> Result<(), String> {
    client(server)
        .sessions
        .delete(id)
        .await
        .map_err(|error| error.to_string())
}

pub async fn rename(server: &ServerConfig, id: &str, title: &str) -> Result<(), String> {
    client(server)
        .sessions
        .update(
            id,
            UpdateSessionDto {
                title: Some(title.to_owned()),
                ..Default::default()
            },
        )
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}
