use zgx::{compose::prelude::*, theme::token};
use zgx_desktop::WindowContext;

use crate::{icons, sidebar::sidebar, state::AppState, workspace::workspace};

fn title_bar(state: &AppState) -> View {
    let title = text_signal({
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
                .unwrap_or_else(|| "Console".into())
        }
    })
    .text_size(12.)
    .text_color(token("console.text_secondary"));

    row()
        .h(40.)
        .w_full()
        .shrink_0()
        .px(12.)
        .gap(10.)
        .items_center()
        .justify_between()
        .bg(token("console.sidebar"))
        .border(1.)
        .border_color(token("console.border"))
        .child(svg("menu", icons::chevron()).w(14.).h(14.))
        .child(title)
        .child(svg("more", icons::settings()).w(14.).h(14.))
}

pub fn shell(state: &AppState, cx: &mut WindowContext) -> View {
    let body = split(
        state.sidebar_width.clone(),
        SplitOptions {
            min: 180.,
            max: 520.,
            min_rest: 320.,
            label: Some("Sidebar width".into()),
            ..Default::default()
        },
        sidebar(state, cx),
        workspace(state),
    );

    column()
        .w_full()
        .h_full()
        .bg(token("console.canvas"))
        .text_color(token("console.text_secondary"))
        .child(title_bar(state))
        .child(body.grow())
}
