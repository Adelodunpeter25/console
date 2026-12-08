use std::collections::HashSet;

use console_core::FsTreeEntry;
use zgx::{reactive::Signal, widgets::Ui};

use crate::{server_config::ServerConfig, state::sessions};

#[derive(Clone)]
pub struct FileTreeState {
    pub entries: Signal<Vec<FsTreeEntry>>,
    pub expanded: Signal<HashSet<String>>,
    pub selected: Signal<Option<String>>,
    pub offset: Signal<f32>,
    pub error: Signal<String>,
}

impl FileTreeState {
    pub fn new(ui: &mut Ui) -> Self {
        Self {
            entries: ui.signal(Vec::new()),
            expanded: ui.signal(HashSet::new()),
            selected: ui.signal(None),
            offset: ui.signal(0.),
            error: ui.signal(String::new()),
        }
    }

    pub fn clear(&self) {
        self.entries.set(Vec::new());
    }

    pub fn apply(&self, entries: Vec<FsTreeEntry>) {
        self.error.set(String::new());
        self.entries.set(entries);
    }

    pub fn fail(&self, error: impl Into<String>) {
        self.error.set(error.into());
        self.entries.set(Vec::new());
    }
}

pub async fn load_entries(server: &ServerConfig, cwd: &str) -> Result<Vec<FsTreeEntry>, String> {
    sessions::client(server)
        .fs
        .get_entries(cwd, Some(6), Some(true))
        .await
        .map_err(|error| error.to_string())
}

impl super::AppState {
    pub async fn load_file(&self, path: &str) {
        let already = self.loading_files.with_untracked(|set| set.contains(path));
        if already {
            return;
        }
        let Some(server) = self
            .selected_session
            .get()
            .as_deref()
            .and_then(|id| self.server_for_session(id))
            .or_else(|| self.servers.first().cloned())
        else {
            return;
        };
        self.loading_files.update(|set| {
            set.insert(path.to_owned());
        });
        let client = sessions::client(&server);
        let result = client
            .fs
            .read_file(path)
            .await
            .map(|file| file.content)
            .map_err(|err| err.to_string());
        self.open_files.update(|map| {
            map.insert(path.to_owned(), result);
        });
        self.loading_files.update(|set| {
            set.remove(path);
        });
    }

    pub async fn load_file_tree(&self) {
        let Some(session) = self.selected_session.with_untracked(|selected| {
            selected.as_deref().and_then(|id| {
                self.sessions.with_untracked(|sessions| {
                    sessions.iter().find(|session| session.id == id).cloned()
                })
            })
        }) else {
            self.file_tree.clear();
            return;
        };
        if session.cwd.trim().is_empty() {
            self.file_tree.clear();
            return;
        }
        let Some(server) = self.server_for_session(&session.id) else {
            return;
        };
        match load_entries(&server, &session.cwd).await {
            Ok(entries) => self.file_tree.apply(entries),
            Err(error) => self.file_tree.fail(error),
        }
    }
}
