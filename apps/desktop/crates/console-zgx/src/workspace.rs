use std::{collections::HashSet, rc::Rc};

use console_core::{LeafPaneNode, WorkspaceTabConfig};
use zgx::{compose::prelude::*, theme::token};

use crate::{
    components::{
        common, editor, markdown,
        terminal::TerminalPane,
        workspace::{MenuAction, NewTabMenuProvider, WorkspaceTabBar},
    },
    icons::{IconName, app_icon},
    state::{AppState, workspace as workspace_state},
};
use zgx::terminal::TerminalOptions;

fn tab_config(tab: &workspace_state::Tab) -> WorkspaceTabConfig {
    match tab.title.as_str() {
        "Terminal" => WorkspaceTabConfig::Terminal {
            terminal_id: tab.id.to_string(),
            title: tab.title.clone(),
            project_id: None,
            last_active_at_ms: None,
        },
        "Changes" => WorkspaceTabConfig::ChangesReview {
            session_id: tab.id.to_string(),
            commit: None,
            server_id: None,
            title: tab.title.clone(),
            project_id: None,
            last_active_at_ms: None,
        },
        _ => WorkspaceTabConfig::Chat {
            session_id: tab.id.to_string(),
            title: tab.title.clone(),
            provider: None,
            project_id: None,
            last_active_at_ms: None,
        },
    }
}

fn tab_index(tab_id: &str) -> Option<usize> {
    tab_id.rsplit(':').next()?.parse().ok()
}

fn add_tab(state: &AppState, title: &str) {
    let next = state
        .tabs
        .with_untracked(|tabs| workspace_state::next_id(tabs));
    state.tabs.update(|tabs| {
        workspace_state::add(tabs, title.to_owned());
    });
    state.active_tab.set(next);
}

fn close_tab(state: &AppState, id: usize) {
    state.tabs.update(|tabs| workspace_state::close(tabs, id));
    let remaining = state
        .tabs
        .with_untracked(|tabs| tabs.iter().map(|tab| tab.id).collect::<Vec<_>>());
    if state.active_tab.with_untracked(|active| *active == id) {
        if let Some(first) = remaining.first() {
            state.active_tab.set(*first);
        } else {
            add_tab(state, "Chat");
        }
    }
}

fn tab_strip(state: &AppState) -> View {
    let build = state.clone();
    component(move |_| {
        let tabs = build.tabs.get();
        let active = build.active_tab.get();
        let configs: Vec<WorkspaceTabConfig> = tabs.iter().map(tab_config).collect();
        let active_id = configs
            .iter()
            .find(|config| tab_index(&config.id()) == Some(active))
            .map(WorkspaceTabConfig::id);
        let pane = LeafPaneNode {
            id: "main".to_owned(),
            tabs: configs,
            active_tab_id: active_id,
        };

        let select_state = build.clone();
        let on_select = move |_pane: &str, tab_id: &str| {
            if let Some(index) = tab_index(tab_id) {
                select_state.active_tab.set(index);
            }
        };
        let close_state = build.clone();
        let on_close = move |_pane: &str, tab_id: &str| {
            if let Some(index) = tab_index(tab_id) {
                close_tab(&close_state, index);
            }
        };
        let close_pane = |_: &str| {};
        let new_menu_state = build.clone();
        let new_tab_menu: NewTabMenuProvider = Rc::new(move |pane_id| {
            if pane_id != "main" {
                return None;
            }
            let chat = new_menu_state.clone();
            let changes = new_menu_state.clone();
            let terminal = new_menu_state.clone();
            let items: Vec<(String, MenuAction)> = vec![
                ("Chat".into(), Rc::new(move || add_tab(&chat, "Chat"))),
                (
                    "Changes".into(),
                    Rc::new(move || add_tab(&changes, "Changes")),
                ),
                (
                    "Terminal".into(),
                    Rc::new(move || add_tab(&terminal, "Terminal")),
                ),
            ];
            Some(items)
        });

        WorkspaceTabBar::new(
            pane,
            true,
            on_select,
            on_close,
            false,
            close_pane,
            build.tab_dragging.clone(),
        )
        .with_new_tab_menu(Some(new_tab_menu))
        .with_dirty_paths(HashSet::new())
        .render()
    })
    .w_full()
}

fn chat_content(state: &AppState) -> View {
    let sessions = state.sessions.get();
    let selected = state.selected_session.get();
    let session = selected
        .as_deref()
        .and_then(|id| sessions.iter().find(|session| session.id == id));
    let markdown_text = session
        .map(|session| {
            format!(
                "# {}\n\n{} · {} · {}\n\n`{}`\n\nThis session is loaded from the Console server. The transcript views arrive in Wave 2.",
                session.display_title(),
                session.server,
                session.project(),
                session.status,
                session.id
            )
        })
        .unwrap_or_else(|| "## No session selected\n\nSelect a chat in the sidebar.".into());
    column()
        .w_full()
        .grow()
        .p(18.)
        .bg(token("console.chat"))
        .child(markdown::render_blocks(markdown::parse_blocks(&markdown_text)).grow())
}

fn changes_content() -> View {
    let path = "docs/plan/zgx-port.md";
    let text = include_str!("../../../../../docs/plan/zgx-port.md");
    editor::file_viewer(path, text.to_owned(), true)
}

fn terminal_content(state: &AppState) -> View {
    let selected = state.selected_session.get();
    let cwd = state.sessions.with_untracked(|sessions| {
        selected
            .as_deref()
            .and_then(|id| sessions.iter().find(|session| session.id == id))
            .map(|session| session.cwd.clone())
    });
    let server = selected
        .as_deref()
        .and_then(|id| state.server_for_session(id))
        .or_else(|| state.servers.first().cloned());
    let Some(server) = server else {
        return common::empty_state(
            IconName::Terminal,
            "No server selected",
            "Pair a Console server before opening a terminal.",
        );
    };
    let cwd = cwd
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok());
    let exe = std::env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "console-zgx".into());
    let options = TerminalOptions {
        command: Some(format!("{exe} --terminal-bridge")),
        working_directory: cwd.clone(),
        env: vec![
            ("CONSOLE_ZGX_TERMINAL_URL".into(), server.url.clone()),
            ("CONSOLE_ZGX_TERMINAL_TOKEN".into(), server.token.clone()),
            (
                "CONSOLE_ZGX_TERMINAL_CWD".into(),
                cwd.map(|path| path.display().to_string())
                    .unwrap_or_else(|| "/".into()),
            ),
        ],
        font_size: Some(12.),
    };

    component(move |cx| {
        let pane = TerminalPane::new(cx, options.clone());
        pane.view()
    })
    .w_full()
    .h_full()
}

fn content_for(state: &AppState, tab: usize) -> View {
    match tab {
        0 => chat_content(state),
        1 => changes_content(),
        2 => terminal_content(state),
        _ => common::empty_state((), "Tab not found", "Close this tab and open another."),
    }
}

fn servers_pane(state: &AppState) -> View {
    column()
        .w_full()
        .h_full()
        .p(16.)
        .gap(10.)
        .bg(token("console.sidebar"))
        .child(
            text("Servers")
                .text_size(13.)
                .font_weight(600)
                .text_color(token("console.text")),
        )
        .child(
            keyed(
                {
                    let servers = state.servers.clone();
                    move || (0..servers.len()).collect::<Vec<_>>()
                },
                {
                    let servers = state.servers.clone();
                    let sessions = state.sessions.clone();
                    let error = state.error.clone();
                    move |index, _| {
                        let server = servers[index].clone();
                        let count = sessions
                            .get()
                            .iter()
                            .filter(|s| s.server == server.name)
                            .count();
                        column()
                            .p(10.)
                            .gap(4.)
                            .rounded(8.)
                            .bg(token("console.surface"))
                            .child(
                                row()
                                    .gap(6.)
                                    .items_center()
                                    .child(app_icon(IconName::Server, 14.))
                                    .child(text(server.name.clone()).text_size(12.)),
                            )
                            .child(
                                text(format!("{} · {}", count, server.url))
                                    .text_size(10.)
                                    .text_color(token("console.text_tertiary")),
                            )
                            .child(
                                text_signal({
                                    let error = error.clone();
                                    let name = server.name.clone();
                                    move || {
                                        let error = error.get();
                                        if error.contains(&name) {
                                            "unavailable".into()
                                        } else {
                                            "online".into()
                                        }
                                    }
                                })
                                .text_size(10.)
                                .text_color(token("console.text_tertiary")),
                            )
                    }
                },
            )
            .grow(),
        )
}

pub fn workspace(state: &AppState) -> View {
    let split_toggle_width = state.split_width.clone();
    let split_label_width = split_toggle_width.clone();
    let split_button = row()
        .h(22.)
        .shrink_0()
        .px(6.)
        .items_center()
        .rounded(4.)
        .text_size(10.)
        .text_color(token("console.text_tertiary"))
        .child(text_signal(move || {
            if split_label_width.get() < 10. {
                "Servers".into()
            } else {
                "Hide".into()
            }
        }))
        .on_click(move || {
            let next = if split_toggle_width.get() < 10. {
                300.
            } else {
                0.
            };
            split_toggle_width.set(next);
        });

    let header = row()
        .h(38.)
        .w_full()
        .shrink_0()
        .items_center()
        .gap(6.)
        .px(4.)
        .bg(token("console.canvas"))
        .child(tab_strip(state).grow())
        .child(split_button);

    let active = state.active_tab.clone();
    let selected = state.selected_session.clone();
    let content = keyed(
        move || {
            vec![format!(
                "{}:{}",
                active.get(),
                selected.get().unwrap_or_default()
            )]
        },
        {
            let content_state = state.clone();
            move |key: String, _| {
                let tab = key
                    .split(':')
                    .next()
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(0);
                content_for(&content_state, tab)
            }
        },
    );

    column()
        .w_full()
        .h_full()
        .bg(token("console.chat"))
        .child(header)
        .child(
            split(
                state.split_width.clone(),
                SplitOptions {
                    second: true,
                    max: 420.,
                    min_rest: 320.,
                    label: Some("Servers pane".into()),
                    ..Default::default()
                },
                content,
                servers_pane(state),
            )
            .grow(),
        )
}
