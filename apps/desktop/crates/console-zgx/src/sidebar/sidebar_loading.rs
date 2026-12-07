use zgx::{compose::prelude::*, theme::token};

use crate::state::AppState;

pub fn status_line(state: &AppState) -> View {
    text_signal({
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
    .px(8.)
    .py(2.)
    .text_size(10.)
    .text_color(token("console.text_ghost"))
}

pub fn empty_state() -> View {
    column()
        .grow()
        .items_center()
        .justify_center()
        .gap(6.)
        .text_color(token("console.text_tertiary"))
        .child(
            text("No tasks yet")
                .text_size(12.)
                .text_color(token("console.text_tertiary")),
        )
}
