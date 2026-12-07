use zgx::{reactive::Signal, widgets::Ui};

use crate::{
    backend::{self, RemoteSession},
    server_config::ServerConfig,
};

#[derive(Clone, PartialEq, Eq)]
pub struct Tab {
    pub id: usize,
    pub title: String,
}

#[derive(Clone)]
pub struct AppState {
    pub servers: Vec<ServerConfig>,
    pub server_filter: Signal<Option<usize>>,
    pub sessions: Signal<Vec<RemoteSession>>,
    pub loading: Signal<bool>,
    pub error: Signal<String>,
    pub query: Signal<String>,
    pub selected_session: Signal<Option<String>>,
    pub workspaces_collapsed: Signal<bool>,
    pub collapsed_projects: Signal<Vec<String>>,
    pub tabs: Signal<Vec<Tab>>,
    pub active_tab: Signal<usize>,
    pub sidebar_offset: Signal<f32>,
    pub sidebar_width: Signal<f32>,
    pub split_width: Signal<f32>,
}

impl AppState {
    pub fn new(ui: &mut Ui, servers: Vec<ServerConfig>) -> Self {
        Self {
            servers,
            server_filter: ui.signal(None),
            sessions: ui.signal(Vec::new()),
            loading: ui.signal(true),
            error: ui.signal(String::new()),
            query: ui.signal(String::new()),
            selected_session: ui.signal(None),
            workspaces_collapsed: ui.signal(false),
            collapsed_projects: ui.signal(Vec::new()),
            tabs: ui.signal(vec![
                Tab {
                    id: 0,
                    title: "Chat".into(),
                },
                Tab {
                    id: 1,
                    title: "Changes".into(),
                },
                Tab {
                    id: 2,
                    title: "Terminal".into(),
                },
            ]),
            active_tab: ui.signal(0),
            sidebar_offset: ui.signal(0.),
            sidebar_width: ui.signal(260.),
            split_width: ui.signal(0.),
        }
    }

    pub async fn refresh(&self) {
        self.loading.set(true);
        let (sessions, errors) = backend::load_sessions(self.servers.clone()).await;
        let selected = self.selected_session.get();
        let selected_exists = selected
            .as_deref()
            .is_some_and(|id| sessions.iter().any(|session| session.id == id));
        self.sessions.set(sessions);
        if !selected_exists {
            self.selected_session.set(
                self.sessions
                    .with_untracked(|sessions| sessions.first().map(|session| session.id.clone())),
            );
        }
        self.error.set(errors.join("\n"));
        self.loading.set(false);
    }
}
