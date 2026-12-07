pub mod errors;
pub mod events;
pub mod layout;
pub mod projects;
pub mod providers;
pub mod sessions;
pub mod settings;
pub mod workspace;

use std::collections::HashMap;

use console_core::{ConsoleClient, ConsoleSettings, Model, ProjectInfo, ProviderCatalogEntry};
use zgx::{reactive::Signal, widgets::Ui};

pub use sessions::RemoteSession;
pub use workspace::Tab;

use crate::server_config::ServerConfig;

#[derive(Clone)]
pub struct AppState {
    pub servers: Vec<ServerConfig>,
    pub server_filter: Signal<Option<usize>>,
    pub sessions: Signal<Vec<RemoteSession>>,
    pub loading: Signal<bool>,
    pub error: Signal<String>,
    pub error_log: Signal<Vec<String>>,
    pub query: Signal<String>,
    pub selected_session: Signal<Option<String>>,
    pub workspaces_collapsed: Signal<bool>,
    pub collapsed_projects: Signal<Vec<String>>,
    pub projects: Signal<Vec<ProjectInfo>>,
    pub selected_project: Signal<Option<String>>,
    pub providers: Signal<Vec<ProviderCatalogEntry>>,
    pub models: Signal<HashMap<String, Vec<Model>>>,
    pub settings: Signal<Option<ConsoleSettings>>,
    pub event_log: Signal<Vec<String>>,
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
            error_log: ui.signal(Vec::new()),
            query: ui.signal(String::new()),
            selected_session: ui.signal(None),
            workspaces_collapsed: ui.signal(false),
            collapsed_projects: ui.signal(Vec::new()),
            projects: ui.signal(Vec::new()),
            selected_project: ui.signal(None),
            providers: ui.signal(Vec::new()),
            models: ui.signal(HashMap::new()),
            settings: ui.signal(None),
            event_log: ui.signal(Vec::new()),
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
            sidebar_width: ui.signal(layout::SIDEBAR_DEFAULT_WIDTH),
            split_width: ui.signal(0.),
        }
    }

    pub fn client_for_server(&self, name: &str) -> Option<ConsoleClient> {
        self.servers
            .iter()
            .find(|server| server.name == name)
            .map(sessions::client)
    }

    pub fn client_for_index(&self, index: usize) -> Option<ConsoleClient> {
        self.servers.get(index).map(sessions::client)
    }

    pub fn server_for_session(&self, id: &str) -> Option<ServerConfig> {
        let name = self.sessions.with_untracked(|sessions| {
            sessions
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.server.clone())
        })?;
        self.servers
            .iter()
            .find(|server| server.name == name)
            .cloned()
    }

    pub async fn refresh(&self) {
        self.loading.set(true);

        let (session_rows, session_errors) = sessions::load(&self.servers).await;
        let selected = self.selected_session.get();
        let selected_exists = selected
            .as_deref()
            .is_some_and(|id| session_rows.iter().any(|session| session.id == id));
        self.sessions.set(session_rows);
        if !selected_exists {
            self.selected_session.set(
                self.sessions
                    .with_untracked(|sessions| sessions.first().map(|session| session.id.clone())),
            );
        }

        let (project_rows, project_errors) = projects::load(&self.servers).await;
        self.projects.set(project_rows);

        let server = self.servers.first().cloned();
        let mut errors = session_errors;
        errors.extend(project_errors);
        if let Some(server) = server {
            match providers::load_catalog(&server).await {
                Ok(catalog) => {
                    let names: Vec<_> = catalog.iter().map(|entry| entry.name.clone()).collect();
                    self.providers.set(catalog.clone());
                    let mut models = HashMap::new();
                    for name in names {
                        if let Ok(rows) = providers::load_models(&server, &name).await {
                            models.insert(name, rows);
                        }
                    }
                    self.models.set(providers::merge_live(&catalog, &models));
                }
                Err(error) => errors.push(error),
            }
            match settings::load(&server).await {
                Ok(value) => {
                    self.settings.set(Some(value));
                }
                Err(error) => errors.push(error),
            }
        }

        self.error.set(errors.join("\n"));
        errors::clear(self.error_log.clone());
        errors::push(
            self.error_log.clone(),
            format!("refreshed {} servers", self.servers.len()),
        );
        self.loading.set(false);
    }

    pub async fn watch_events(&self, index: usize) {
        let Some(server) = self.servers.get(index).cloned() else {
            return;
        };
        let state = self.clone();
        if let Err(error) = events::watch(&server, None, move |frame| {
            let summary = events::summarize(&frame);
            state.event_log.update(|log| {
                log.push(summary);
                if log.len() > 64 {
                    log.remove(0);
                }
            });
            if events::is_reset(&frame) {
                state
                    .event_log
                    .update(|log| log.push("bus reset: refresh needed".into()));
            }
        })
        .await
        {
            errors::push(self.error_log.clone(), error);
        }
    }
}
