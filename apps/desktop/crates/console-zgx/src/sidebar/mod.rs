mod group_header;
mod item_row;
mod session_card;
mod session_item;
mod sidebar_loading;

use zgx::{compose::prelude::*, reactive::Signal, theme::token};
use zgx_desktop::{TaskSpawner, WindowContext};

use crate::{
    backend::{self, RemoteSession},
    icons::{IconName, app_icon},
    state::AppState,
};

#[derive(Clone)]
enum Row {
    Server {
        index: usize,
        count: usize,
    },
    Project {
        server: usize,
        key: String,
        name: String,
        count: usize,
    },
    Section {
        key: String,
        label: &'static str,
        count: usize,
    },
    Session(String),
    Search(String),
}

fn collapse_key(signal: Signal<Vec<String>>, key: String) -> impl FnMut() + 'static {
    move || {
        signal.update(|keys| {
            if let Some(at) = keys.iter().position(|each| each == &key) {
                keys.remove(at);
            } else {
                keys.push(key.clone());
            }
        });
    }
}

fn is_collapsed(keys: &[String], key: &str) -> bool {
    keys.iter().any(|each| each == key)
}

fn sessions_for_server(sessions: &[RemoteSession], server: &str) -> Vec<RemoteSession> {
    sessions
        .iter()
        .filter(|session| session.server == server)
        .cloned()
        .collect()
}

fn rows(state: &AppState) -> Vec<Row> {
    let query = state.query.get().trim().to_ascii_lowercase();
    let filter = state.server_filter.get();
    let sessions = state.sessions.get();
    let collapsed = state.collapsed_projects.get();
    let collapsed_all = state.workspaces_collapsed.get();
    let mut rows = Vec::new();

    if !query.is_empty() {
        rows.push(Row::Search("Search Results".into()));
        for session in sessions {
            if filter.is_some_and(|selected| {
                state
                    .servers
                    .get(selected)
                    .is_none_or(|server| server.name != session.server)
            }) {
                continue;
            }
            if session
                .display_title()
                .to_ascii_lowercase()
                .contains(&query)
                || session.project().to_ascii_lowercase().contains(&query)
                || session.server.to_ascii_lowercase().contains(&query)
            {
                rows.push(Row::Session(session.id));
            }
        }
        return rows;
    }

    if collapsed_all {
        return rows;
    }

    let visible: Vec<RemoteSession> = sessions
        .into_iter()
        .filter(|session| {
            filter.is_none_or(|selected| {
                state
                    .servers
                    .get(selected)
                    .is_some_and(|server| server.name == session.server)
            })
        })
        .collect();

    let pinned: Vec<_> = visible
        .iter()
        .filter(|session| session.pinned)
        .cloned()
        .collect();
    if !pinned.is_empty() {
        let key = "@pinned".to_string();
        rows.push(Row::Section {
            key: key.clone(),
            label: "Pinned",
            count: pinned.len(),
        });
        if !is_collapsed(&collapsed, &key) {
            rows.extend(pinned.into_iter().map(|session| Row::Session(session.id)));
        }
    }

    for (server_index, server) in state.servers.iter().enumerate() {
        if filter.is_some_and(|selected| selected != server_index) {
            continue;
        }
        let owned = sessions_for_server(&visible, &server.name);
        if owned.is_empty() {
            continue;
        }
        rows.push(Row::Server {
            index: server_index,
            count: owned.len(),
        });

        let mut projects: Vec<String> = Vec::new();
        for session in &owned {
            if session.pinned || session.settled {
                continue;
            }
            let project = session.project();
            if !projects.contains(&project) {
                projects.push(project);
            }
        }

        for project in projects {
            let group: Vec<RemoteSession> = owned
                .iter()
                .filter(|session| {
                    !session.pinned && !session.settled && session.project() == project
                })
                .cloned()
                .collect();
            if group.is_empty() {
                continue;
            }
            let key = format!("{server_index}:{project}");
            rows.push(Row::Project {
                server: server_index,
                key: key.clone(),
                name: project,
                count: group.len(),
            });
            if !is_collapsed(&collapsed, &key) {
                rows.extend(group.into_iter().map(|session| Row::Session(session.id)));
            }
        }
    }

    let settled: Vec<_> = visible
        .iter()
        .filter(|session| !session.pinned && session.settled)
        .cloned()
        .collect();
    if !settled.is_empty() {
        let key = "@settled".to_string();
        rows.push(Row::Section {
            key: key.clone(),
            label: "Settled",
            count: settled.len(),
        });
        if !is_collapsed(&collapsed, &key) {
            rows.extend(settled.into_iter().map(|session| Row::Session(session.id)));
        }
    }

    rows
}

fn create_session(state: &AppState, tasks: &TaskSpawner, server_index: usize) {
    let Some(server) = state.servers.get(server_index).cloned() else {
        return;
    };
    let refresh = state.clone();
    tasks.spawn(async move {
        if let Err(error) = backend::create_session(&server).await {
            refresh.error.set(error);
        }
        refresh.refresh().await;
    });
}

fn row_height(row: &Row) -> f32 {
    match row {
        Row::Server { .. } | Row::Project { .. } | Row::Section { .. } | Row::Search(_) => 36.,
        Row::Session(_) => 55.,
    }
}

fn build_row(state: &AppState, tasks: &TaskSpawner, row: Row) -> View {
    match row {
        Row::Server { index, count } => {
            let name = state.servers[index].name.clone();
            group_header::server_header(name, count)
        }
        Row::Project {
            server,
            key,
            name,
            count,
        } => group_header::project_header(
            key.clone(),
            name,
            count,
            collapse_key(state.collapsed_projects.clone(), key),
            {
                let created = state.clone();
                let tasks = tasks.clone();
                move || create_session(&created, &tasks, server)
            },
        ),
        Row::Section { key, label, count } => group_header::section_header(
            label,
            count,
            collapse_key(state.collapsed_projects.clone(), key),
        ),
        Row::Session(id) => {
            let sessions = state.sessions.get();
            match sessions.iter().find(|session| session.id == id) {
                Some(session) => session_item::session_row(state, session),
                None => div().h(row_height(&Row::Session(id))),
            }
        }
        Row::Search(label) => group_header::search_results_header(label),
    }
}

fn action_row(state: &AppState, tasks: &TaskSpawner) -> View {
    let search = text_input("Search", state.query.clone())
        .h(32.)
        .grow()
        .px(6.)
        .rounded(7.)
        .bg(token("console.surface"))
        .text_size(13.)
        .text_color(token("console.text"));
    let created = state.clone();
    let tasks = tasks.clone();
    let compose = row()
        .w(32.)
        .h(32.)
        .shrink_0()
        .items_center()
        .justify_center()
        .rounded(7.)
        .bg(token("console.surface"))
        .text_color(token("console.text_secondary"))
        .hover(|style| style.bg(token("console.sidebar_item")))
        .tooltip("New chat")
        .child(app_icon(IconName::Compose, 16.))
        .on_click(move || {
            let server = created.server_filter.get().unwrap_or(0);
            create_session(&created, &tasks, server);
        });

    row()
        .h(38.)
        .gap(6.)
        .items_center()
        .text_color(token("console.text_secondary"))
        .child(app_icon(IconName::Search, 14.))
        .child(search)
        .child(compose)
}

fn server_filter(state: &AppState) -> View {
    let toggle = state.clone();
    let label = text_signal({
        let servers = state.servers.clone();
        let filter = state.server_filter.clone();
        move || match filter.get() {
            Some(index) => servers
                .get(index)
                .map(|server| server.name.clone())
                .unwrap_or_else(|| "Server".into()),
            None => "All servers".into(),
        }
    })
    .text_size(11.)
    .text_color(token("console.text_secondary"));

    row()
        .h(24.)
        .px(8.)
        .gap(5.)
        .items_center()
        .rounded(6.)
        .bg(token("console.overlay"))
        .text_color(token("console.text_secondary"))
        .hover(|style| style.bg(token("console.overlay_strong")))
        .child(app_icon(IconName::Server, 11.))
        .child(label)
        .child(app_icon(IconName::ChevronDown, 11.))
        .on_click(move || {
            let count = toggle.servers.len();
            toggle.server_filter.update(|filter| {
                *filter = match *filter {
                    None => Some(0),
                    Some(index) if index + 1 < count => Some(index + 1),
                    Some(_) => None,
                };
            });
        })
}

pub fn sidebar(state: &AppState, cx: &WindowContext) -> View {
    let tasks = cx.tasks.clone();
    let list_state = state.clone();
    let build_state = state.clone();
    let build_tasks = tasks.clone();
    let list = virtual_list(
        state.sidebar_offset.clone(),
        55.,
        4,
        move || rows(&list_state).len(),
        |index| index,
        move |_, index, _| match rows(&build_state).get(index).cloned() {
            Some(row) => build_row(&build_state, &build_tasks, row),
            None => div().h(48.),
        },
    );

    let footer = row()
        .h(40.)
        .w_full()
        .shrink_0()
        .px(6.)
        .items_center()
        .justify_between()
        .child(
            row()
                .w(26.)
                .h(26.)
                .items_center()
                .justify_center()
                .rounded(6.)
                .text_color(token("console.text_tertiary"))
                .hover(|style| style.bg(token("console.overlay")))
                .tooltip("Settings")
                .child(app_icon(IconName::Settings, 15.)),
        )
        .child(
            text_signal({
                let filter = state.server_filter.clone();
                let servers = state.servers.clone();
                move || match filter.get() {
                    Some(index) => servers
                        .get(index)
                        .map(|server| server.url.clone())
                        .unwrap_or_default(),
                    None => format!("{} servers", servers.len()),
                }
            })
            .text_size(10.)
            .text_color(token("console.text_ghost")),
        );

    let list = list.grow().scrollbar(true);

    column()
        .w_full()
        .h_full()
        .px(12.)
        .pt(4.)
        .pb(2.)
        .gap(4.)
        .bg(token("console.sidebar"))
        .child(action_row(state, &tasks))
        .child(server_filter(state))
        .child(sidebar_loading::status_line(state))
        .child(group_header::workspaces_label(
            state.workspaces_collapsed.clone(),
        ))
        .child(list)
        .child(footer)
}
