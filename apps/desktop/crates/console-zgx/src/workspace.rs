use zgx::{compose::prelude::*, theme::token};

use crate::{
    components::{common, editor, markdown, terminal::TerminalPane},
    icons::{IconName, app_icon},
    state::{AppState, workspace as workspace_state},
};
use zgx::terminal::TerminalOptions;

#[derive(Clone)]
struct TabDrag {
    id: usize,
    title: String,
}

fn tab_strip(state: &AppState) -> View {
    let keys = state.clone();
    let build = state.clone();
    let tabs = keyed(
        move || keys.tabs.get().iter().map(|tab| tab.id).collect::<Vec<_>>(),
        move |id, _| {
            let titles = build.tabs.clone();
            let title = titles.with_untracked(|tabs| {
                tabs.iter()
                    .find(|tab| tab.id == id)
                    .map(|tab| tab.title.clone())
                    .unwrap_or_else(|| "Tab".into())
            });
            let active = build.active_tab.clone();
            let choose = build.active_tab.clone();
            let reorder = build.tabs.clone();
            let payload = TabDrag {
                id,
                title: title.clone(),
            };

            row()
                .id(format!("tab-{id}"))
                .h(30.)
                .shrink_0()
                .px(10.)
                .gap(6.)
                .items_center()
                .rounded(6.)
                .text_size(12.)
                .reactive_style(move || {
                    let selected = active.get() == id;
                    Styles::new()
                        .bg(if selected {
                            token("console.raised")
                        } else {
                            token("console.canvas")
                        })
                        .text_color(if selected {
                            token("console.text")
                        } else {
                            token("console.text_tertiary")
                        })
                })
                .child(text("◦").text_size(10.))
                .child(text(title.clone()))
                .child(app_icon(IconName::Close, 10.))
                .on_click(move || {
                    choose.set(id);
                })
                .on_drag(move || payload.clone())
                .drag_preview(|drag: &TabDrag| {
                    row()
                        .h(28.)
                        .px(12.)
                        .rounded(6.)
                        .bg(token("console.raised"))
                        .child(text(drag.title.clone()))
                })
                .on_drop(move |drag: &TabDrag, _| {
                    reorder.update(|tabs| workspace_state::reorder(tabs, drag.id, id));
                })
        },
    );

    row()
        .h(38.)
        .w_full()
        .shrink_0()
        .px(4.)
        .gap(2.)
        .items_center()
        .bg(token("console.canvas"))
        .child(tabs.grow())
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
    let add_tabs = state.clone();
    let new_tab = row()
        .h(22.)
        .w(22.)
        .shrink_0()
        .items_center()
        .justify_center()
        .rounded(4.)
        .text_size(14.)
        .text_color(token("console.text_tertiary"))
        .child(text("+"))
        .on_click(move || {
            let next = add_tabs
                .tabs
                .with_untracked(|tabs| workspace_state::next_id(tabs));
            add_tabs.tabs.update(|tabs| {
                workspace_state::add(tabs, format!("Tab {}", next + 1));
            });
            add_tabs.active_tab.set(next);
        });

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
        .child(new_tab)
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
