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
