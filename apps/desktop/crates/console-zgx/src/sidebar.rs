use zgx::{compose::prelude::*, theme::token};
use zgx_desktop::WindowContext;

use crate::{backend, icons, state::AppState};

#[derive(Clone)]
enum Row {
    Header(String),
    Session(String),
}

fn rows(state: &AppState) -> Vec<Row> {
    let query = state.query.get().trim().to_ascii_lowercase();
    let filter = state.server_filter.get();
    let sessions = state.sessions.get();
    let mut rows = Vec::new();

    for (server_index, server) in state.servers.iter().enumerate() {
        if filter.is_some_and(|selected| selected != server_index) {
            continue;
        }
        let owned: Vec<_> = sessions
            .iter()
            .filter(|session| session.server == server.name)
            .filter(|session| {
                query.is_empty()
                    || session
                        .display_title()
                        .to_ascii_lowercase()
                        .contains(&query)
                    || session.project().to_ascii_lowercase().contains(&query)
            })
            .collect();
        if owned.is_empty() {
            continue;
        }
        rows.push(Row::Header(server.name.clone()));

        let mut projects: Vec<String> = Vec::new();
        for session in &owned {
            let project = session.project();
            if !projects.contains(&project) {
                projects.push(project);
            }
        }
        for project in projects {
            let group: Vec<_> = owned
                .iter()
                .filter(|session| session.project() == project)
                .collect();
            if group.is_empty() {
                continue;
            }
            rows.push(Row::Header(format!("  {project}")));
            let pinned: Vec<_> = group.iter().filter(|session| session.pinned).collect();
            let rest: Vec<_> = group.iter().filter(|session| !session.pinned).collect();
            if !pinned.is_empty() {
                rows.push(Row::Header("    PINNED".into()));
                rows.extend(
                    pinned
                        .into_iter()
                        .map(|session| Row::Session(session.id.clone())),
                );
            }
            rows.extend(
                rest.into_iter()
                    .map(|session| Row::Session(session.id.clone())),
            );
        }
    }
    rows
}

fn status_color(status: &str) -> zgx::theme::TokenId {
    match status {
        "running" | "provisioning" => token("console.accent"),
        "needs_attention" | "unread" => token("console.badge"),
        "done" => token("console.success"),
        _ => token("console.text_tertiary"),
    }
}

fn header_row(label: String, server: bool) -> View {
    row()
        .h(28.)
        .w_full()
        .px(8.)
        .gap(6.)
        .items_center()
        .text_size(11.)
        .font_weight(600)
        .text_color(token("console.text_tertiary"))
        .child(if server {
            svg("server", icons::server()).w(13.).h(13.)
        } else {
            text("⌄").w(12.).text_size(10.)
        })
        .child(text(label))
}

fn session_row(state: &AppState, id: &str) -> View {
    let id = id.to_owned();
    let sessions = state.sessions.with_untracked(|sessions| sessions.clone());
    let Some(session) = sessions.iter().find(|session| session.id == id) else {
        return div().h(48.);
    };
    let selected = state.selected_session.clone();
    let choose = state.selected_session.clone();
    let chosen = id.to_owned();
    let (provider, status) = (session.provider.clone(), session.status.clone());
    let subtitle = format!("{} · {}", session.server, session.project());

    row()
        .id(format!("session-{id}"))
        .h(44.)
        .w_full()
        .px(6.)
        .py(4.)
        .gap(8.)
        .items_center()
        .rounded(6.)
        .text_color(token("console.text_secondary"))
        .reactive_style(move || {
            Styles::new().bg(if selected.get().as_deref() == Some(chosen.as_str()) {
                token("console.sidebar_item")
            } else {
                token("console.canvas")
            })
        })
        .child(
            row()
                .w(16.)
                .h(16.)
                .shrink_0()
                .text_color(status_color(&status))
                .child(svg("provider", icons::provider(&provider)).w(16.).h(16.)),
        )
        .child(
            column()
                .grow()
                .gap(2.)
                .child(
                    text(session.display_title())
                        .text_size(13.)
                        .text_color(token("console.text")),
                )
                .child(
                    text(subtitle)
                        .text_size(11.)
                        .text_color(token("console.text_tertiary")),
                ),
        )
        .child(
            row()
                .w(16.)
                .h(16.)
                .shrink_0()
                .text_color(status_color(&status))
                .child(svg("status", icons::status(&status)).w(16.).h(16.)),
        )
        .on_click(move || {
            choose.set(Some(id.to_owned()));
        })
}

pub fn sidebar(state: &AppState, cx: &mut WindowContext) -> View {
    let search = text_input("Search sessions", state.query.clone())
        .h(32.)
        .grow()
        .px(8.)
        .rounded(7.)
        .bg(token("console.surface"))
        .text_size(13.)
        .text_color(token("console.text"));

    let new_state = state.clone();
    let new_tasks = cx.tasks.clone();
    let new_session = row()
        .h(32.)
        .w(32.)
        .shrink_0()
        .items_center()
        .justify_center()
        .rounded(7.)
        .bg(token("console.surface"))
        .child(svg("new session", icons::compose()).w(16.).h(16.))
        .text_color(token("console.text_secondary"))
        .on_click(move || {
            let Some(server) = new_state
                .servers
                .get(new_state.server_filter.get().unwrap_or(0))
                .cloned()
            else {
                return;
            };
            let refresh = new_state.clone();
            new_tasks.spawn(async move {
                if let Err(error) = backend::create_session(&server).await {
                    refresh.error.set(error);
                }
                refresh.refresh().await;
            });
        });

    let server_state = state.clone();
    let server_button = row()
        .h(26.)
        .px(8.)
        .gap(6.)
        .items_center()
        .rounded(6.)
        .bg(token("console.surface"))
        .text_size(11.)
        .text_color(token("console.text_secondary"))
        .child(svg("server", icons::server()).w(12.).h(12.))
        .child(text_signal({
            let servers = state.servers.clone();
            let filter = state.server_filter.clone();
            move || match filter.get() {
                Some(index) => servers
                    .get(index)
                    .map(|server| server.name.clone())
                    .unwrap_or_else(|| "Server".into()),
                None => "All servers".into(),
            }
        }))
        .on_click(move || {
            let count = server_state.servers.len();
            server_state.server_filter.update(|filter| {
                *filter = match *filter {
                    None => Some(0),
                    Some(index) if index + 1 < count => Some(index + 1),
                    Some(_) => None,
                };
            });
        });

    let list_state = state.clone();
    let build_state = state.clone();
    let list = virtual_list(
        state.sidebar_offset.clone(),
        48.,
        4,
        move || rows(&list_state).len(),
        |index| index,
        move |_, index, _| match rows(&build_state).get(index).cloned() {
            Some(Row::Header(label)) => {
                let server = !label.starts_with(' ');
                header_row(label, server)
            }
            Some(Row::Session(id)) => session_row(&build_state, &id),
            None => div().h(48.),
        },
    )
    .grow()
    .scrollbar(true);

    let status = text_signal({
        let loading = state.loading.clone();
        let error = state.error.clone();
        let sessions = state.sessions.clone();
        let servers = state.servers.len();
        move || {
            if loading.get() {
                "Loading sessions…".into()
            } else {
                let error = error.get();
                if !error.is_empty() {
                    error.lines().next().unwrap_or("Server error").into()
                } else {
                    format!("{} sessions · {} servers", sessions.get().len(), servers)
                }
            }
        }
    })
    .text_size(10.)
    .text_color(token("console.text_tertiary"));

    column()
        .w_full()
        .h_full()
        .px(12.)
        .pt(4.)
        .pb(2.)
        .gap(4.)
        .bg(token("console.sidebar"))
        .child(
            row()
                .h(38.)
                .gap(6.)
                .items_center()
                .text_color(token("console.text_tertiary"))
                .child(svg("search", icons::search()).w(14.).h(14.))
                .child(search)
                .child(new_session),
        )
        .child(server_button)
        .child(status)
        .child(list)
        .child(
            row()
                .h(38.)
                .shrink_0()
                .px(6.)
                .items_center()
                .justify_between()
                .child(svg("settings", icons::settings()).w(15.).h(15.))
                .child(
                    text("Settings")
                        .text_size(11.)
                        .text_color(token("console.text_tertiary")),
                ),
        )
}
