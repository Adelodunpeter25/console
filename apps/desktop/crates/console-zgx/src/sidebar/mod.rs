use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use console_core::ProjectInfo;
use zgx::compose::{View, prelude::*};
use zgx_desktop::{TaskSpawner, WindowContext};

use crate::{
    components::layout::{
        Action, Action1, DraftSummary, EnvironmentRow, SessionRowMeta, SidebarView,
    },
    state::{AppState, layout, sessions},
};

#[derive(Clone, Copy)]
enum SessionAction {
    TogglePin,
    Pin(bool),
    Settle,
    Unsettle,
    MarkRead,
    Delete,
}

fn run_session_action(state: &AppState, tasks: &TaskSpawner, id: String, action: SessionAction) {
    let Some(server) = state.server_for_session(&id) else {
        return;
    };
    let action = match action {
        SessionAction::TogglePin => {
            let pinned = state.sessions.with_untracked(|sessions| {
                sessions
                    .iter()
                    .find(|session| session.id == id)
                    .is_some_and(|session| session.pinned)
            });
            SessionAction::Pin(!pinned)
        }
        other => other,
    };
    let refresh = state.clone();
    tasks.spawn(async move {
        let result = match action {
            SessionAction::Pin(pinned) => sessions::set_pinned(&server, &id, pinned).await,
            SessionAction::Settle => sessions::settle(&server, &id).await,
            SessionAction::Unsettle => sessions::unsettle(&server, &id).await,
            SessionAction::MarkRead => sessions::mark_read(&server, &id).await,
            SessionAction::Delete => sessions::delete(&server, &id).await,
            SessionAction::TogglePin => Ok(()),
        };
        if let Err(error) = result {
            refresh.error.set(error);
        }
        refresh.refresh().await;
    });
}

fn create_session(state: &AppState, tasks: &TaskSpawner, server_index: usize) {
    let Some(server) = state.servers.get(server_index).cloned() else {
        return;
    };
    let refresh = state.clone();
    tasks.spawn(async move {
        if let Err(error) = sessions::create(&server).await {
            refresh.error.set(error);
        }
        refresh.refresh().await;
    });
}

fn environments(state: &AppState) -> Vec<EnvironmentRow> {
    let errors = state.error.get();
    state
        .servers
        .iter()
        .map(|server| EnvironmentRow {
            id: server.name.clone(),
            name: server.name.clone(),
            reachable: !errors.contains(&server.name),
        })
        .collect()
}

fn draft_summaries(state: &AppState) -> Vec<DraftSummary> {
    state
        .drafts
        .by_key
        .values()
        .filter(|draft| !draft.text.trim().is_empty())
        .map(|draft| DraftSummary {
            session_id: Some(draft.key.clone()),
            title: draft
                .text
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            preview: draft.text.clone(),
            project_name: None,
            updated_at: draft.updated_at,
        })
        .collect()
}

fn toggle_collapsed(state: &AppState, key: &str) -> Action {
    let collapsed = state.collapsed_projects.clone();
    let key = key.to_owned();
    Rc::new(move || layout::toggle_section(collapsed.clone(), key.clone()))
}

fn sidebar_key(state: &AppState) -> String {
    let sessions = state
        .sessions
        .get()
        .iter()
        .map(|session| {
            format!(
                "{}:{}:{}:{}",
                session.id, session.status, session.pinned, session.settled
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let projects = state
        .projects
        .get()
        .iter()
        .map(|project| format!("{}:{}", project.id, project.name))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{sessions}|{projects}|{}|{}|{:?}|{}|{}|{}|{}|{:?}|{:?}|{}",
        state.loading.get(),
        state.error.get(),
        state.selected_session.get(),
        state.query.get(),
        state.search_active.get(),
        state.workspaces_collapsed.get(),
        state.server_filter.get().unwrap_or(usize::MAX),
        state.collapsed_projects.get(),
        state.renaming_session.get(),
        state.rename_input.get()
    )
}

pub fn sidebar(state: &AppState, cx: &WindowContext) -> View {
    let tasks = cx.tasks.clone();
    let build_state = state.clone();
    let build_tasks = tasks.clone();
    let key_state = state.clone();

    keyed(
        move || vec![sidebar_key(&key_state)],
        move |_key: String, _| build_sidebar(&build_state, &build_tasks),
    )
    .w_full()
    .h_full()
}

fn build_sidebar(state: &AppState, tasks: &TaskSpawner) -> View {
    let state = state.clone();
    let tasks = tasks.clone();
    let rows: Rc<[console_core::SessionListItem]> = state
        .sessions
        .get()
        .iter()
        .map(|session| session.row.clone())
        .collect::<Vec<_>>()
        .into();
    let project_rows: Rc<[ProjectInfo]> = state.projects.get().into();
    let collapsed_vec = state.collapsed_projects.get();
    let collapsed: Rc<HashSet<String>> = Rc::new(collapsed_vec.iter().cloned().collect());
    let selected = state.selected_session.get();
    let environments = environments(&state);
    let env_filter = state
        .server_filter
        .get()
        .and_then(|index| state.servers.get(index).map(|server| server.name.clone()));
    let (automation_sessions, webhook_sessions) = state.automation.scheduled_session_sets();
    let running_sessions: HashMap<String, i64> = rows
        .iter()
        .filter(|row| row.row_status == "running" || row.row_status == "working")
        .map(|row| (row.id.clone(), row.updated_at))
        .collect();
    let waiting_sessions: HashSet<String> = rows
        .iter()
        .filter(|row| row.row_status == "needs_attention")
        .map(|row| row.id.clone())
        .collect();
    let host_badges: HashMap<String, SessionRowMeta> = state
        .sessions
        .get()
        .iter()
        .map(|session| {
            (
                session.id.clone(),
                SessionRowMeta {
                    host: Some(session.server.clone()),
                },
            )
        })
        .collect();

    let state_for_select = state.clone();
    let tasks_for_select = tasks.clone();
    let on_select: Action1<String> = Rc::new(move |id| {
        let session = state_for_select
            .sessions
            .with_untracked(|sessions| sessions.iter().find(|session| session.id == id).cloned());
        if let Some(session) = session {
            state_for_select.open_chat_session(&session);
        } else {
            state_for_select.selected_session.set(Some(id.clone()));
        }
        let load_state = state_for_select.clone();
        let load_id = id.clone();
        tasks_for_select.spawn(async move {
            load_state.load_chat(&load_id).await;
            load_state.load_file_tree().await;
        });
        if let Some(server) = state_for_select.server_for_session(&id) {
            let refresh = state_for_select.clone();
            tasks_for_select.spawn(async move {
                let _ = sessions::mark_read(&server, &id).await;
                refresh.refresh().await;
            });
        }
    });

    let state_for_new = state.clone();
    let tasks_for_new = tasks.clone();
    let on_new_chat: Action = Rc::new(move || {
        let server = state_for_new.server_filter.get().unwrap_or(0);
        create_session(&state_for_new, &tasks_for_new, server);
    });

    let state_for_project = state.clone();
    let tasks_for_project = tasks.clone();
    let on_new_chat_in_project: Action1<String> = Rc::new(move |_project| {
        let server = state_for_project.server_filter.get().unwrap_or(0);
        create_session(&state_for_project, &tasks_for_project, server);
    });

    let state_for_search = state.clone();
    let on_search: Action = Rc::new(move || {
        state_for_search.search_active.set(true);
    });
    let state_for_start_search = state.clone();
    let on_start_search: Action = Rc::new(move || {
        state_for_start_search.search_active.set(true);
    });
    let state_for_clear_search = state.clone();
    let on_clear_search: Action = Rc::new(move || {
        if state_for_clear_search
            .query
            .with_untracked(|query| query.trim().is_empty())
        {
            state_for_clear_search.search_active.set(false);
        } else {
            state_for_clear_search.query.set(String::new());
        }
    });
    let state_for_close_search = state.clone();
    let on_close_search: Action = Rc::new(move || {
        state_for_close_search.query.set(String::new());
        state_for_close_search.search_active.set(false);
    });

    let state_for_toggle_workspaces = state.clone();
    let on_toggle_workspaces: Action = Rc::new(move || {
        let next = !state_for_toggle_workspaces.workspaces_collapsed.get();
        state_for_toggle_workspaces.workspaces_collapsed.set(next);
    });
    let on_toggle_project: Action1<String> = {
        let collapsed = state.collapsed_projects.clone();
        Rc::new(move |key| layout::toggle_section(collapsed.clone(), key))
    };
    let on_toggle_pinned = toggle_collapsed(&state, "@pinned");
    let on_toggle_settled = toggle_collapsed(&state, "@settled");

    let state_for_pin = state.clone();
    let tasks_for_pin = tasks.clone();
    let on_toggle_pin: Action1<String> = Rc::new(move |id| {
        run_session_action(&state_for_pin, &tasks_for_pin, id, SessionAction::TogglePin);
    });
    let state_for_settle = state.clone();
    let tasks_for_settle = tasks.clone();
    let on_settle: Action1<String> = Rc::new(move |id| {
        run_session_action(
            &state_for_settle,
            &tasks_for_settle,
            id,
            SessionAction::Settle,
        );
    });
    let state_for_unsettle = state.clone();
    let tasks_for_unsettle = tasks.clone();
    let on_unsettle: Action1<String> = Rc::new(move |id| {
        run_session_action(
            &state_for_unsettle,
            &tasks_for_unsettle,
            id,
            SessionAction::Unsettle,
        );
    });
    let state_for_read = state.clone();
    let tasks_for_read = tasks.clone();
    let on_read: Action1<String> = Rc::new(move |id| {
        run_session_action(
            &state_for_read,
            &tasks_for_read,
            id,
            SessionAction::MarkRead,
        );
    });
    let state_for_delete = state.clone();
    let tasks_for_delete = tasks.clone();
    let on_delete: Action1<String> = Rc::new(move |id| {
        run_session_action(
            &state_for_delete,
            &tasks_for_delete,
            id,
            SessionAction::Delete,
        );
    });

    let state_for_retry = state.clone();
    let tasks_for_retry = tasks.clone();
    let retry: Action = Rc::new(move || {
        let state = state_for_retry.clone();
        let tasks = tasks_for_retry.clone();
        tasks.spawn(async move {
            state.refresh().await;
        });
    });

    let on_open_in_new_window: Action1<String> = Rc::new(|_| {});
    let on_rename: Action1<String> = Rc::new(|_| {});
    let noop: Action = Rc::new(|| {});
    let on_resize_start: Action1<f32> = Rc::new(|_| {});
    let settings_state = state.clone();
    let on_open_settings: Action = Rc::new(move || {
        settings_state.open_secondary_tab(console_core::WorkspaceTabConfig::Settings {
            title: "Settings".into(),
            active_tab: None,
            last_active_at_ms: Some(crate::state::panes::now_ms()),
        });
    });

    let env_filter_open = state.env_filter_open.clone();
    let state_for_env = state.clone();
    let on_select_env: Action1<Option<String>> = Rc::new(move |name| {
        let index = name.and_then(|name| {
            state_for_env
                .servers
                .iter()
                .position(|server| server.name == name)
        });
        state_for_env.server_filter.set(index);
        state_for_env.env_filter_open.set(false);
    });

    SidebarView::new(
        true,
        state.sidebar_width.get(),
        rows,
        project_rows,
        selected,
        collapsed,
        running_sessions,
        waiting_sessions,
        draft_summaries(&state),
        collapsed_vec.iter().any(|key| key == "@pinned"),
        state.workspaces_collapsed.get(),
        collapsed_vec.iter().any(|key| key == "@settled"),
        environments,
        on_select,
        on_open_in_new_window,
        on_new_chat,
        on_new_chat_in_project,
        on_search,
        on_toggle_project,
        on_toggle_pinned,
        on_toggle_workspaces,
        on_toggle_settled,
        on_rename,
        noop.clone(),
        noop.clone(),
        on_toggle_pin,
        on_settle,
        on_unsettle,
        on_read,
        on_delete,
        None,
        None,
        on_resize_start,
        on_open_settings,
    )
    .search(
        state.search_active.get(),
        state.query.get(),
        Some(state.query.clone()),
        on_start_search,
        on_clear_search,
        on_close_search,
    )
    .scheduled_sessions(automation_sessions, webhook_sessions)
    .multihost(host_badges, env_filter, env_filter_open, on_select_env)
    .loading(state.loading.get())
    .retry_unreachable(retry)
    .render(state.sidebar_offset.clone())
    .w_full()
    .h_full()
}
