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
