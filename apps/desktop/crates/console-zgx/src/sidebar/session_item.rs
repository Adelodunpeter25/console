use zgx::{
    compose::prelude::*,
    theme::{TokenId, token},
};

use crate::{
    backend::RemoteSession,
    icons::{IconName, app_icon},
    state::AppState,
};

use super::{
    item_row::{STATUS_SLOT, row_container, status_slot, title_label},
    session_card::session_card,
};

fn status_icon(status: &str) -> IconName {
    match status {
        "running" | "provisioning" => IconName::LoaderCircle,
        "needs_attention" => IconName::Alert,
        "unread" => IconName::MailUnread,
        "done" => IconName::Done,
        _ => IconName::Circle,
    }
}

fn status_color(status: &str) -> TokenId {
    match status {
        "running" | "provisioning" => token("console.accent"),
        "needs_attention" | "unread" => token("console.badge"),
        "done" => token("console.success"),
        _ => token("console.text_ghost"),
    }
}

pub fn session_row(state: &AppState, session: &RemoteSession) -> View {
    let selected = state.selected_session.clone();
    let choose = state.selected_session.clone();
    let selected_for_row = selected.clone();
    let row_id = session.id.clone();
    let row_match = session.id.clone();
    let selected_for_title = selected.clone();
    let title_match = session.id.clone();
    let click_id = session.id.clone();

    let status = session.status.clone();
    let status_view = if status == "quiet" {
        status_slot()
    } else {
        status_slot()
            .text_color(status_color(&status))
            .child(app_icon(status_icon(&status), 15.))
    };

    let meta = session.server.clone();
    let title = session.display_title();
    let settled = session.settled;

    row_container(row_id, move || {
        selected_for_row.get().as_deref() == Some(row_match.as_str())
    })
    .opacity(if settled { 0.7 } else { 1. })
    .child(status_view)
    .child(
        column()
            .grow()
            .min_w(0.)
            .gap(2.)
            .child(title_label(title, move || {
                selected_for_title.get().as_deref() == Some(title_match.as_str())
            }))
            .child(
                text(meta)
                    .text_size(11.5)
                    .text_color(token("console.text_ghost")),
            ),
    )
    .tooltip(session_card(session))
    .on_click(move || {
        choose.set(Some(click_id.clone()));
    })
}
