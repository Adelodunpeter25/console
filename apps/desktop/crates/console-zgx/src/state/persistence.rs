use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PersistedState {
    pub sidebar_width: f32,
    pub sidebar_visible: bool,
    pub collapsed_projects: Vec<String>,
    pub selected_server_id: Option<String>,
    pub last_chat_server_id: Option<String>,
    pub chat_servers: HashMap<String, String>,
    pub window: Option<WindowState>,
    pub onboarding_seen: bool,
}

impl PersistedState {
    pub fn merge(&mut self, other: PersistedState) {
        if other.sidebar_width > 0. {
            self.sidebar_width = other.sidebar_width;
        }
        self.sidebar_visible = other.sidebar_visible;
        self.collapsed_projects = other.collapsed_projects;
        self.selected_server_id = other.selected_server_id;
        self.last_chat_server_id = other.last_chat_server_id;
        self.chat_servers = other.chat_servers;
        if other.window.is_some() {
            self.window = other.window;
        }
        self.onboarding_seen |= other.onboarding_seen;
    }

    pub fn server_for_chat(&self, chat_id: &str) -> Option<&str> {
        self.chat_servers.get(chat_id).map(String::as_str)
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedWorkspaceLayout {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub root: console_core::WorkspaceNode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_pane_id: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkspacesDocument {
    version: u32,
    workspaces: Vec<PersistedWorkspaceLayout>,
}

fn workspace_layout_path() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
        });
    base.unwrap_or_else(std::env::temp_dir)
        .join("console-zgx")
        .join("workspace-layout.json")
}

pub fn load_workspace_layout() -> Option<PersistedWorkspaceLayout> {
    let bytes = std::fs::read(workspace_layout_path()).ok()?;
    let document: WorkspacesDocument = serde_json::from_slice(&bytes).ok()?;
    (document.version == 1)
        .then(|| document.workspaces.into_iter().next())
        .flatten()
}

pub fn save_workspace_layout(layout: &PersistedWorkspaceLayout) {
    let path = workspace_layout_path();
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let document = WorkspacesDocument {
        version: 1,
        workspaces: vec![layout.clone()],
    };
    let Ok(bytes) = serde_json::to_vec(&document) else {
        return;
    };
    let _ = std::fs::write(path, bytes);
}
