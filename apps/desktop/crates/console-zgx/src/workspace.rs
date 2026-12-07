use zgx::{compose::prelude::*, theme::token};

use crate::{
    icons::{IconName, app_icon},
    state::AppState,
};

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
                    reorder.update(|tabs| {
                        if drag.id == id {
                            return;
                        }
                        let Some(from) = tabs.iter().position(|tab| tab.id == drag.id) else {
                            return;
                        };
                        let moved = tabs.remove(from);
                        let to = tabs
                            .iter()
                            .position(|tab| tab.id == id)
                            .unwrap_or(tabs.len());
                        tabs.insert(to, moved);
                    });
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

fn selected_session(state: &AppState) -> View {
    column()
        .w_full()
        .grow()
        .p(22.)
        .gap(12.)
        .bg(token("console.chat"))
        .child(
            text_signal({
                let sessions = state.sessions.clone();
                let selected = state.selected_session.clone();
                move || {
                    selected
                        .get()
                        .and_then(|id| {
                            sessions
                                .get()
                                .into_iter()
                                .find(|session| session.id == id)
                                .map(|session| session.display_title())
                        })
                        .unwrap_or_else(|| "Select a session".into())
                }
            })
            .text_size(20.)
            .font_weight(600)
            .text_color(token("console.text")),
        )
        .child(
            text_signal({
                let sessions = state.sessions.clone();
                let selected = state.selected_session.clone();
                move || {
                    selected
                        .get()
                        .and_then(|id| {
                            sessions
                                .get()
                                .into_iter()
                                .find(|session| session.id == id)
                                .map(|session| {
                                    format!(
                                        "{} · {} · {} · {}",
                                        session.server,
                                        session.project(),
                                        session.status,
                                        session.id
                                    )
                                })
                        })
                        .unwrap_or_else(|| {
                            "Sessions are read from the configured dev servers.".into()
                        })
                }
            })
            .text_wrap(true)
            .text_size(12.)
            .line_height(18.)
            .text_color(token("console.text_secondary")),
        )
        .child(div().grow())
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
                .with_untracked(|tabs| tabs.iter().map(|tab| tab.id).max().unwrap_or(0) + 1);
            add_tabs.tabs.update(|tabs| {
                tabs.push(crate::state::Tab {
                    id: next,
                    title: format!("Tab {}", next + 1),
                });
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
                selected_session(state),
                servers_pane(state),
            )
            .grow(),
        )
}
