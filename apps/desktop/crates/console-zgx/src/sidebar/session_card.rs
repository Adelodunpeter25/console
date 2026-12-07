use zgx::{compose::prelude::*, theme::token};

use crate::{icons::provider_app_icon, state::sessions::RemoteSession};

pub fn session_card(session: &RemoteSession) -> View {
    column()
        .w(280.)
        .p(10.)
        .gap(5.)
        .rounded(8.)
        .bg(token("console.raised"))
        .border(1.)
        .border_color(token("console.border"))
        .child(
            row()
                .gap(7.)
                .items_center()
                .text_color(token("console.text_secondary"))
                .child(provider_app_icon(&session.provider, 14.))
                .child(
                    text(session.display_title())
                        .min_w(0.)
                        .truncate()
                        .text_size(12.5)
                        .font_weight(600)
                        .text_color(token("console.text")),
                ),
        )
        .child(
            text(format!("{} · {}", session.server, session.project()))
                .text_size(11.)
                .text_color(token("console.text_tertiary")),
        )
        .child(
            text(session.cwd.clone())
                .w_full()
                .truncate()
                .text_size(10.)
                .text_color(token("console.text_ghost")),
        )
        .child(
            text(format!("{} · {}", session.status, session.id))
                .text_size(10.)
                .text_color(token("console.text_ghost")),
        )
}
