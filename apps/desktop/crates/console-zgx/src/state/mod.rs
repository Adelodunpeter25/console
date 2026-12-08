// The state layer is assembled ahead of the views that will consume it.
#![allow(dead_code)]

pub mod actions;
pub mod attachments;
pub mod auth;
pub mod automation;
pub mod chat;
pub mod composer;
pub mod device;
pub mod drafts;
pub mod environment;
pub mod errors;
pub mod events;
pub mod file_saves;
pub mod file_tree;
pub mod integrations;
pub mod layout;
pub mod notifications;
pub mod onboarding;
pub mod panes;
pub mod persistence;
pub mod projects;
pub mod providers;
pub mod sessions;
pub mod settings;
pub mod tabs;
pub mod updates;
pub mod usage;
pub mod viewers;
pub mod workspace;
pub mod workspace_snapshot;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use console_core::{
    ConsoleClient, ConsoleSettings, Model, ProjectInfo, ProviderCatalogEntry, WorkspaceTabConfig,
};
use zgx::{reactive::Signal, widgets::Ui};

pub use sessions::RemoteSession;
pub use workspace::Tab;

use self::{
    actions::GlobalActionState,
    attachments::AttachmentStore,
    auth::AuthState,
    automation::AutomationState,
    chat::ChatState,
    composer::{AutocompleteState, ExecutionState, FloatingComposer},
    device::PortForwardState,
    drafts::DraftStore,
    environment::{Environment, EnvironmentState, PersistedEnvironmentState},
    file_saves::FileSaveState,
    file_tree::FileTreeState,
    integrations::IntegrationsState,
    notifications::NotificationState,
    onboarding::OnboardingState,
    panes::{PaneState, RestoredDesk, now_ms},
    persistence::PersistedState,
    updates::UpdateState,
    usage::UsageState,
    viewers::{AnnotationState, ChangesReviewState, FileCommentStore},
};

use crate::components::chat::ToolCallsState;
use crate::server_config::ServerConfig;

#[derive(Clone)]
pub struct AppState {
    pub ui: zgx::widgets::WeakUi,
    pub tasks: zgx_desktop::TaskSpawner,
    pub servers: Vec<ServerConfig>,
    pub server_filter: Signal<Option<usize>>,
    pub env_filter_open: Signal<bool>,
    pub sessions: Signal<Vec<RemoteSession>>,
    pub loading: Signal<bool>,
    pub error: Signal<String>,
    pub error_log: Signal<Vec<String>>,
    pub query: Signal<String>,
    pub search_active: Signal<bool>,
    pub renaming_session: Signal<Option<String>>,
    pub rename_input: Signal<String>,
    pub tab_dragging: Signal<bool>,
    pub workspace_seeded: Signal<bool>,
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
    pub chat: Signal<ChatState>,
    pub chat_scroll: Signal<f32>,
    pub composer_text: Signal<String>,
    pub open_files: Signal<HashMap<String, Result<String, String>>>,
    pub loading_files: Signal<HashSet<String>>,
    pub open_diffs: Signal<HashMap<String, Result<String, String>>>,
    pub loading_diffs: Signal<HashSet<String>>,
    pub tool_calls_state: Rc<RefCell<ToolCallsState>>,
    pub thinking_expanded: Rc<RefCell<HashSet<String>>>,
    pub expanded_user_messages: Rc<RefCell<HashSet<String>>>,
    pub changes_expanded: Rc<RefCell<HashSet<String>>>,
    pub transcript_ui_rev: Signal<u64>,
    pub panes: Signal<PaneState>,
    pub environments: EnvironmentState,
    pub drafts: DraftStore,
    pub attachments: AttachmentStore,
    pub file_saves: FileSaveState,
    pub file_tree: FileTreeState,
    pub auth: AuthState,
    pub usage: UsageState,
    pub integrations: IntegrationsState,
    pub updates: UpdateState,
    pub onboarding: OnboardingState,
    pub automation: AutomationState,
    pub composer: FloatingComposer,
    pub autocomplete: AutocompleteState,
    pub execution: ExecutionState,
    pub viewers: ChangesReviewState,
    pub annotations: AnnotationState,
    pub comments: FileCommentStore,
    pub ports: PortForwardState,
    pub notifications: NotificationState,
    pub actions: GlobalActionState,
    pub persisted: PersistedState,
}

impl AppState {
    pub fn new(ui: &mut Ui, tasks: zgx_desktop::TaskSpawner, servers: Vec<ServerConfig>) -> Self {
        let persisted_environments = servers.iter().map(Environment::from).collect();
        let saved_workspace = persistence::load_workspace_layout();
        let workspace_seeded = saved_workspace.as_ref().is_some_and(|saved| {
            saved.root.leaves().iter().any(|leaf| {
                leaf.tabs
                    .iter()
                    .any(|tab| !matches!(tab, WorkspaceTabConfig::Chat { .. }))
            })
        });
        Self {
            ui: ui.downgrade(),
            tasks,
            servers,
            server_filter: ui.signal(None),
            env_filter_open: ui.signal(false),
            sessions: ui.signal(Vec::new()),
            loading: ui.signal(true),
            error: ui.signal(String::new()),
            error_log: ui.signal(Vec::new()),
            query: ui.signal(String::new()),
            search_active: ui.signal(false),
            renaming_session: ui.signal(None),
            rename_input: ui.signal(String::new()),
            tab_dragging: ui.signal(false),
            workspace_seeded: ui.signal(workspace_seeded),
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
            chat: ui.signal(ChatState::new()),
            chat_scroll: ui.signal(0.),
            composer_text: ui.signal(String::new()),
            open_files: ui.signal(HashMap::new()),
            loading_files: ui.signal(HashSet::new()),
            open_diffs: ui.signal(HashMap::new()),
            loading_diffs: ui.signal(HashSet::new()),
            tool_calls_state: Rc::new(RefCell::new(ToolCallsState::default())),
            thinking_expanded: Rc::new(RefCell::new(HashSet::new())),
            expanded_user_messages: Rc::new(RefCell::new(HashSet::new())),
            changes_expanded: Rc::new(RefCell::new(HashSet::new())),
            transcript_ui_rev: ui.signal(0),
            panes: ui.signal({
                let width = layout::SIDEBAR_DEFAULT_WIDTH;
                match saved_workspace {
                    Some(saved) => PaneState::restored(
                        vec![RestoredDesk {
                            key: None,
                            root: saved.root,
                            active_pane_id: saved.active_pane_id,
                        }],
                        None,
                        width,
                    ),
                    None => PaneState::new(None, width),
                }
            }),
            environments: EnvironmentState::new(PersistedEnvironmentState {
                environments: persisted_environments,
                ..Default::default()
            }),
            drafts: DraftStore::new(),
            attachments: AttachmentStore::new(),
            file_saves: FileSaveState::new(),
            file_tree: FileTreeState::new(ui),
            auth: AuthState::default(),
            usage: UsageState::default(),
            integrations: IntegrationsState::default(),
            updates: UpdateState::default(),
            onboarding: OnboardingState::default(),
            automation: AutomationState::default(),
            composer: FloatingComposer::default(),
            autocomplete: AutocompleteState::default(),
            execution: ExecutionState::default(),
            viewers: ChangesReviewState::default(),
            annotations: AnnotationState::default(),
            comments: FileCommentStore::default(),
            ports: PortForwardState::default(),
            notifications: NotificationState::default(),
            actions: GlobalActionState::default(),
            persisted: PersistedState::default(),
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

    pub async fn load_diff(&self, path: &str, turn_index: Option<u32>) {
        let already = self.loading_diffs.with_untracked(|set| set.contains(path));
        if already {
            return;
        }
        let selected = self.selected_session.get();
        let Some(server) = selected
            .as_deref()
            .and_then(|id| self.server_for_session(id))
            .or_else(|| self.servers.first().cloned())
        else {
            return;
        };
        self.loading_diffs.update(|set| {
            set.insert(path.to_owned());
        });
        let client = sessions::client(&server);
        let result = if let (Some(session_id), Some(turn)) = (selected.as_deref(), turn_index) {
            client
                .sessions
                .get_change_diff(session_id, path, u64::from(turn))
                .await
                .map_err(|err| err.to_string())
        } else {
            let cwd = selected.as_deref().and_then(|id| {
                self.sessions.with_untracked(|sessions| {
                    sessions
                        .iter()
                        .find(|s| s.id == id)
                        .map(|s| s.cwd.clone())
                })
            });
            client
                .git
                .get_diff(cwd.as_deref(), Some(path), None)
                .await
                .map(|d| d.diff)
                .map_err(|err| err.to_string())
        };
        self.open_diffs.update(|map| {
            map.insert(path.to_owned(), result);
        });
        self.loading_diffs.update(|set| {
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
        match file_tree::load_entries(&server, &session.cwd).await {
            Ok(entries) => self.file_tree.apply(entries),
            Err(error) => self.file_tree.fail(error),
        }
    }

    pub async fn load_chat(&self, session_id: &str) {
        let Some(server) = self.server_for_session(session_id) else {
            return;
        };
        let client = sessions::client(&server);
        let switching = self
            .chat
            .with_untracked(|chat| chat.session_id.as_deref() != Some(session_id));
        if switching {
            self.chat
                .update(|chat| crate::state::chat::open(chat, session_id));
        }
        match crate::state::chat::load(&client, session_id).await {
            Ok(snapshot) => {
                let working = snapshot.header.status == "working";
                self.chat
                    .update(|chat| crate::state::chat::apply_snapshot(chat, session_id, snapshot));
                if working {
                    let app = self.clone();
                    let sid = session_id.to_owned();
                    self.tasks.spawn(async move {
                        app.attach_run_stream(&sid).await;
                    });
                }
            }
            Err(error) => {
                self.chat
                    .update(|chat| crate::state::chat::set_error(chat, error));
            }
        };
    }

    pub async fn attach_run_stream(&self, session_id: &str) {
        let Some(server) = self.server_for_session(session_id) else {
            return;
        };
        let client = sessions::client(&server);
        let Ok(mut stream) = client.runs.attach_run_stream(session_id, None).await else {
            return;
        };
        use futures_util::StreamExt;
        while let Some(item) = stream.next().await {
            if self.selected_session.with_untracked(|s| s.as_deref() != Some(session_id)) {
                break;
            }
            match item {
                Ok(item) => {
                    let should_reload = matches!(
                        item.event,
                        console_core::AgentSessionEvent::ModelStreamStart { .. }
                            | console_core::AgentSessionEvent::ModelStreamEnd { .. }
                            | console_core::AgentSessionEvent::ToolExecutionStart { .. }
                            | console_core::AgentSessionEvent::ToolExecutionResult { .. }
                            | console_core::AgentSessionEvent::ToolExecutionEnd { .. }
                            | console_core::AgentSessionEvent::TurnEnd { .. }
                            | console_core::AgentSessionEvent::SessionEnd
                            | console_core::AgentSessionEvent::Error { .. }
                    );
                    if should_reload {
                        if let Ok(snapshot) = crate::state::chat::load(&client, session_id).await {
                            self.chat.update(|chat| {
                                crate::state::chat::apply_snapshot(chat, session_id, snapshot)
                            });
                        }
                    }
                }
                Err(_) => break,
            }
        }
        if let Ok(snapshot) = crate::state::chat::load(&client, session_id).await {
            self.chat
                .update(|chat| crate::state::chat::apply_snapshot(chat, session_id, snapshot));
        }
    }

    pub async fn send_prompt(&self, session_id: &str, prompt: String) {
        let trimmed = prompt.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        let Some(server) = self.server_for_session(session_id) else {
            return;
        };
        let client = sessions::client(&server);
        self.composer_text.set(String::new());
        self.chat.update(|chat| {
            if chat.session_id.as_deref() == Some(session_id) {
                let ts = now_ms() / 1000;
                chat.turns.push(console_core::Turn {
                    id: format!("optimistic-{ts}"),
                    created_at: Some(ts),
                    user: Some(console_core::AgentMessage::User {
                        id: None,
                        content: trimmed.clone(),
                        annotations: None,
                        context_files: None,
                        created_at: Some(ts),
                        approval_mode: None,
                        attachments: None,
                        source: None,
                    }),
                    wake_label: None,
                    run: None,
                    responses: Vec::new(),
                });
                if let Some(header) = chat.header.as_mut() {
                    header.status = "working".to_owned();
                }
            }
        });
        let dto = console_core::RunPromptDto {
            prompt: trimmed,
            context_files: None,
            model_id: None,
            provider: None,
            approval_mode: None,
            thinking_level: None,
            attachments: None,
            annotations: None,
        };
        match client.runs.stream_prompt(session_id, dto).await {
            Ok(mut stream) => {
                use futures_util::StreamExt;
                while let Some(item) = stream.next().await {
                    if item.is_err() {
                        break;
                    }
                }
            }
            Err(error) => {
                self.chat
                    .update(|chat| crate::state::chat::set_error(chat, error.to_string()));
            }
        }
        self.load_chat(session_id).await;
        self.refresh().await;
    }

    pub async fn abort_run(&self, session_id: &str) {
        let Some(server) = self.server_for_session(session_id) else {
            return;
        };
        let client = sessions::client(&server);
        let _ = client.runs.abort(session_id).await;
        self.load_chat(session_id).await;
        self.refresh().await;
    }

    pub async fn fork_session(&self, session_id: &str, message_id: &str) {
        let Some(server) = self.server_for_session(session_id) else {
            return;
        };
        let client = sessions::client(&server);
        if let Ok(forked) = crate::state::chat::fork(&client, session_id, message_id).await {
            self.selected_session.set(Some(forked.id.clone()));
            self.refresh().await;
        }
    }

    pub fn seed_default_files_tab(&self) {
        if self.workspace_seeded.get() {
            return;
        }
        self.workspace_seeded.set(true);
        let has_secondary = self.panes.with_untracked(|panes| {
            panes.root.leaves().iter().any(|leaf| {
                leaf.tabs
                    .iter()
                    .any(|tab| !matches!(tab, WorkspaceTabConfig::Chat { .. }))
            })
        });
        if has_secondary {
            return;
        }
        let project = self.selected_session.get().and_then(|id| {
            self.sessions
                .with_untracked(|sessions| {
                    sessions.iter().find(|session| session.id == id).cloned()
                })
                .and_then(|session| session.row.project_id.clone())
        });
        self.open_secondary_tab(WorkspaceTabConfig::FileTree {
            title: "Files".into(),
            project_id: project,
            last_active_at_ms: Some(now_ms()),
        });
    }

    pub fn save_workspace_layout(&self) {
        let panes = self.panes.get();
        let active_tab_id = panes
            .active_pane_id
            .as_deref()
            .and_then(|pane_id| panes.leaf(pane_id))
            .and_then(|leaf| leaf.active_tab_id.clone());
        let selected = self.selected_session.with_untracked(Clone::clone);
        let row = selected.as_deref().and_then(|id| {
            self.sessions.with_untracked(|sessions| {
                sessions.iter().find(|session| session.id == id).cloned()
            })
        });
        let layout = persistence::PersistedWorkspaceLayout {
            id: selected.clone().unwrap_or_else(|| "__default__".into()),
            project_id: row
                .as_ref()
                .and_then(|session| session.row.project_id.clone()),
            cwd: row.as_ref().map(|session| session.cwd.clone()),
            name: row.as_ref().map(|session| session.display_title()),
            root: panes.root.clone(),
            active_tab_id,
            active_pane_id: panes.active_pane_id.clone(),
        };
        persistence::save_workspace_layout(&layout);

        if let (Some(session_id), Some(server)) =
            (selected, self.server_for_session(layout.id.as_str()))
        {
            if let Ok(layout_json) = serde_json::to_string(&layout) {
                tokio::spawn(async move {
                    let client = sessions::client(&server);
                    let _ = client
                        .sessions
                        .put_layout(&session_id, 0, &layout_json)
                        .await;
                });
            }
        }
    }

    pub fn workspace_key_for_session(&self, session: &RemoteSession) -> Option<String> {
        let project = self.projects.with_untracked(|projects| {
            session
                .row
                .project_id
                .as_deref()
                .and_then(|id| projects.iter().find(|p| p.id == id))
                .or_else(|| {
                    (!session.cwd.is_empty())
                        .then(|| projects.iter().find(|p| p.path == session.cwd))
                        .flatten()
                })
                .cloned()
        });
        let raw_key = match project {
            Some(project) => Some(
                match console_core::session_checkout_path(&session.row, Some(&project.path)) {
                    Some(path) => console_core::worktree_workspace_key(&project.id, path),
                    None => console_core::session_workspace_key(&project.id, &session.id),
                },
            ),
            None => console_core::workspace_key_for_session(&session.row, None),
        };
        raw_key.map(|key| format!("{}:{key}", session.server))
    }

    pub fn open_chat_session(&self, session: &RemoteSession) {
        let switching = self
            .selected_session
            .with_untracked(|s| s.as_deref() != Some(session.id.as_str()));
        if switching {
            self.tool_calls_state.borrow_mut().clear();
            self.thinking_expanded.borrow_mut().clear();
            self.expanded_user_messages.borrow_mut().clear();
            self.changes_expanded.borrow_mut().clear();
            self.transcript_ui_rev.update(|r| *r += 1);
        }
        let target_key = self.workspace_key_for_session(session);
        let tab = tabs::chat_tab(
            &session.id,
            session.display_title(),
            (!session.provider.is_empty()).then(|| session.provider.clone()),
            session.row.project_id.clone(),
        );
        let tab_id = tab.id();
        let mut needs_files_seed = false;
        self.panes.update(|panes| {
            if target_key.is_some() {
                panes.switch_desk(target_key.clone());
            }
            if let Some(pane) = panes.chat_pane_for_session(&session.id) {
                panes.select_tab(&pane, &tab_id, now_ms());
            } else {
                panes.open_chat_tab(&session.id, tab, now_ms());
            }
            needs_files_seed = !panes.root.leaves().iter().any(|leaf| {
                leaf.tabs
                    .iter()
                    .any(|t| !matches!(t, WorkspaceTabConfig::Chat { .. }))
            });
        });
        self.selected_session.set(Some(session.id.clone()));
        if needs_files_seed {
            self.open_secondary_tab(WorkspaceTabConfig::FileTree {
                title: "Files".into(),
                project_id: session.row.project_id.clone(),
                last_active_at_ms: Some(now_ms()),
            });
        } else {
            self.save_workspace_layout();
        }
    }

    pub fn open_secondary_tab(&self, tab: WorkspaceTabConfig) {
        self.panes.update(|panes| {
            let pane = panes.target_subtab_pane_id();
            panes.open_tab(&pane, tab, now_ms());
        });
        self.save_workspace_layout();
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
        if let Some(session) = self.selected_session.with_untracked(|selected| {
            selected.as_deref().and_then(|id| {
                self.sessions.with_untracked(|sessions| {
                    sessions.iter().find(|session| session.id == id).cloned()
                })
            })
        }) {
            self.open_chat_session(&session);
            self.load_chat(&session.id).await;
            self.seed_default_files_tab();
            self.load_file_tree().await;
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
        let mut cursor: Option<i64> = None;
        let mut backoff_ms: u64 = 1_000;
        loop {
            let state = self.clone();
            let mut next_cursor = cursor;
            let mut needs_refresh = false;
            let mut reload_session: Option<String> = None;
            let res = events::watch(&server, cursor, |frame| {
                let summary = events::summarize(&frame);
                state.event_log.update(|log| {
                    log.push(summary);
                    if log.len() > 64 {
                        log.remove(0);
                    }
                });
                match frame {
                    console_core::BusFrame::Event(event) => {
                        next_cursor = console_shared::cursors::advance(next_cursor, Some(event.seq));
                        match event.entity.as_str() {
                            "session" | "project" => {
                                needs_refresh = true;
                            }
                            "message" => {
                                if let Some(sid) = event
                                    .data
                                    .as_deref()
                                    .and_then(console_shared::realtime::message_session_id)
                                {
                                    if state.selected_session.with_untracked(|s| s.as_deref() == Some(sid.as_str())) {
                                        reload_session = Some(sid);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    console_core::BusFrame::Reset(reset) => {
                        next_cursor = Some(console_shared::cursors::reset(reset.seq));
                        needs_refresh = true;
                    }
                }
                if let Some(sid) = reload_session.take() {
                    let app = state.clone();
                    state.tasks.spawn(async move {
                        app.load_chat(&sid).await;
                    });
                }
                if needs_refresh {
                    needs_refresh = false;
                    let app = state.clone();
                    state.tasks.spawn(async move {
                        app.refresh().await;
                    });
                }
            })
            .await;
            cursor = next_cursor;
            if let Err(error) = res {
                errors::push(self.error_log.clone(), error);
            }
            tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            backoff_ms = console_shared::realtime::next_retry_delay_ms(backoff_ms);
        }
    }
}
