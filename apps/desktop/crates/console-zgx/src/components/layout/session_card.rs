use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::format_time_ago;

/// The mark beside the card's status label.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CardStatusMark {
    /// A plain coloured dot, for states the row has no icon for.
    Dot,
    /// The same icon the sidebar row shows.
    Icon(IconName),
    /// The row's spinner. zgx has no shared repaint clock to lease, so this
    /// draws the same static loader glyph the row shows.
    Spinner,
}

/// Fixed 14px box so icons of different shapes line up with the label.
fn status_mark_slot() -> View {
    row()
        .w(14.)
        .h(14.)
        .shrink_0()
        .items_center()
        .justify_center()
}

/// Render the content inside the session hover card.
///
/// The GPUI port mounts this in a deferred anchored popup driven by a hover
/// manager with open/hide delays; zgx has no deferred anchored layer or
/// hover-state machine, so callers show it with a `popover`/`hoist` of their
/// own. `SidebarHoverManager` is therefore not ported.
#[allow(clippy::too_many_arguments)]
pub fn render_session_card_content(
    title: &str,
    created_at: i64,
    updated_at: i64,
    model_name: Option<&str>,
    project_name: &str,
    environment_name: Option<&str>,
    branch: Option<&str>,
    is_worktree: bool,
    status_label: &str,
    status_color: &'static str,
    status_mark: CardStatusMark,
) -> View {
    let created_ago = if created_at > 0 {
        format_time_ago(created_at)
    } else {
        "recently".to_string()
    };

    let updated_str = if updated_at > 0 {
        let rel = format_time_ago(updated_at);
        if rel == "just now" {
            "updated now".to_string()
        } else {
            format!("updated {rel}")
        }
    } else {
        "updated recently".to_string()
    };

    let subtitle = format!("Created {created_ago}, {updated_str}");

    column()
        .w(290.)
        .p(10.)
        .rounded(8.)
        .border(1.)
        .border_color(token("console.border"))
        .bg(token("console.raised"))
        .flex()
        .flex_col()
        .gap_y(4.)
        .child(
            column()
                .gap_y(2.)
                .child(
                    text(title)
                        .text_size(13.)
                        .line_height(17.)
                        .text_color(token("console.text")),
                )
                .child(
                    text(subtitle)
                        .text_size(11.)
                        .text_color(token("console.text_tertiary")),
                ),
        )
        .child(div().h(1.).bg(token("console.border")))
        .when_some(
            model_name.filter(|model| !model.is_empty()),
            |card, model| {
                card.child(
                    row()
                        .items_center()
                        .gap_x(6.)
                        .text_size(12.)
                        .child(
                            text("Model")
                                .w(60.)
                                .shrink_0()
                                .text_color(token("console.text_tertiary")),
                        )
                        .child(
                            text(model)
                                .grow()
                                .min_w(0.)
                                .truncate()
                                .text_color(token("console.text_secondary")),
                        ),
                )
            },
        )
        .child(
            row()
                .items_center()
                .gap_x(6.)
                .text_size(12.)
                .child(
                    text("Project")
                        .w(60.)
                        .shrink_0()
                        .text_color(token("console.text_tertiary")),
                )
                .child(if project_name == "No Project" {
                    text("No Project")
                        .grow()
                        .min_w(0.)
                        .truncate()
                        .text_color(token("console.text_tertiary"))
                } else {
                    row()
                        .grow()
                        .min_w(0.)
                        .items_center()
                        .gap_x(5.)
                        .text_color(token("console.text_secondary"))
                        .child(app_icon(IconName::Folder, 13.))
                        .child(text(project_name).grow().min_w(0.).truncate())
                }),
        )
        .when_some(environment_name, |card, name| {
            card.child(
                row()
                    .items_center()
                    .gap_x(6.)
                    .text_size(12.)
                    .child(
                        text("Server")
                            .w(60.)
                            .shrink_0()
                            .text_color(token("console.text_tertiary")),
                    )
                    .child(
                        row()
                            .grow()
                            .min_w(0.)
                            .items_center()
                            .gap_x(5.)
                            .text_color(token("console.text_secondary"))
                            .child(app_icon(IconName::Server, 13.))
                            .child(text(name).grow().min_w(0.).truncate()),
                    ),
            )
        })
        .when_some(
            branch.filter(|branch| !branch.is_empty()),
            |card, branch| {
                card.child(
                    row()
                        .items_center()
                        .gap_x(6.)
                        .text_size(12.)
                        .child(
                            text("Branch")
                                .w(60.)
                                .shrink_0()
                                .text_color(token("console.text_tertiary")),
                        )
                        .child(
                            row()
                                .grow()
                                .min_w(0.)
                                .items_center()
                                .gap_x(5.)
                                .text_color(token("console.text_secondary"))
                                .child(app_icon(IconName::GitBranch, 13.))
                                .child(
                                    text(if is_worktree {
                                        format!("{branch} (worktree)")
                                    } else {
                                        branch.to_string()
                                    })
                                    .grow()
                                    .min_w(0.)
                                    .truncate(),
                                ),
                        ),
                )
            },
        )
        .child(
            row()
                .items_center()
                .gap_x(6.)
                .text_size(12.)
                .child(
                    text("Status")
                        .w(60.)
                        .shrink_0()
                        .text_color(token("console.text_tertiary")),
                )
                .child(
                    row()
                        .grow()
                        .min_w(0.)
                        .items_center()
                        .gap_x(6.)
                        .child(match status_mark {
                            CardStatusMark::Icon(icon) => status_mark_slot()
                                .text_color(token(status_color))
                                .child(app_icon(icon, 14.)),
                            CardStatusMark::Spinner => status_mark_slot()
                                .text_color(token(status_color))
                                .child(app_icon(IconName::LoaderCircle, 14.)),
                            CardStatusMark::Dot => {
                                div().w(7.).h(7.).rounded(3.5).bg(token(status_color))
                            }
                        })
                        .child(text(status_label).text_color(token("console.text_secondary"))),
                ),
        )
}
