use std::time::Duration;

use console_core::types::PullRequestSummary;
use gpui::{
    AnyElement, Context, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};

use super::filters::{ChecksFilter, DraftFilter, ReviewFilter, Scope, StateFilter};
use super::view::{Load, PrKey, PullRequestsView};
use crate::primitives::menu::{MenuAlign, MenuItem, dropdown_menu};
use crate::primitives::{ContextMenuHandle, IconName, app_icon, motion};
use crate::theme::Theme;
use crate::utils::time::format_commit_time_ago;

const PULSE_PERIOD: Duration = Duration::from_millis(1400);

pub(super) fn state_color(pr: &PullRequestSummary, theme: &Theme) -> Hsla {
    match pr.state.as_str() {
        "merged" => gpui::rgb(0xB583E8).into(),
        "closed" => theme.danger,
        _ if pr.is_draft => theme.text_tertiary,
        _ => theme.success,
    }
}

pub(super) fn checks_color(state: &str, theme: &Theme) -> Hsla {
    match state {
        "passing" => theme.success,
        "failing" => theme.danger,
        "pending" => theme.warning,
        _ => theme.text_tertiary,
    }
}

pub(super) fn checks_label(state: &str) -> Option<&'static str> {
    match state {
        "passing" => Some("Checks passing"),
        "failing" => Some("Checks failing"),
        "pending" => Some("Checks running"),
        _ => None,
    }
}

fn status_color(pr: &PullRequestSummary, theme: &Theme) -> Hsla {
    match pr.review_decision.as_str() {
        "CHANGES_REQUESTED" => theme.danger,
        "APPROVED" => theme.success,
        _ => state_color(pr, theme),
    }
}

/// A small rounded label in `color` on a faint wash of the same colour.
pub(super) fn pill(text: impl Into<gpui::SharedString>, color: Hsla) -> AnyElement {
    div()
        .flex_none()
        .px(px(8.0))
        .h(px(20.0))
        .flex()
        .items_center()
        .rounded_full()
        .bg(color.opacity(0.14))
        .border_1()
        .border_color(color.opacity(0.25))
        .text_size(px(11.0))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(color)
        .child(text.into())
        .into_any_element()
}

fn diff_counts(pr: &PullRequestSummary, theme: &Theme) -> AnyElement {
    div()
        .flex_none()
        .flex()
        .gap(px(8.0))
        .text_size(px(12.0))
        .children(
            pr.additions
                .map(|n| div().text_color(theme.success).child(format!("+{n}"))),
        )
        .children(
            pr.deletions
                .map(|n| div().text_color(theme.danger).child(format!("-{n}"))),
        )
        .into_any_element()
}

impl PullRequestsView {
    pub(super) fn render_list(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let theme = *theme;
        let rows = self.shown.clone();
        let entity = cx.entity().downgrade();
        // The footer under the last row: placeholders while the next page loads,
        // or the reason it could not.
        let footer_loading = self.loading_more || self.next_cursor.is_some();
        let footer_error = self.more_error.clone();
        let show_repo = self.scope != Scope::Project;

        let content: AnyElement = match &self.rows {
            Load::Loading => skeleton(theme),
            Load::Failed(message) if message.to_lowercase().contains("not connected") => {
                // This server has no token; the others are unaffected, so say so
                // for this one instead of a generic failure.
                notice(
                    theme,
                    "GitHub isn't connected on this server",
                    "Add a personal access token in Settings, then refresh.".to_string(),
                    true,
                    cx,
                )
            }
            Load::Failed(message) => notice(
                theme,
                "Could not load pull requests",
                message.clone(),
                true,
                cx,
            ),
            Load::Ready(_) if rows.is_empty() => notice(
                theme,
                "No pull requests",
                "Nothing matches these filters.".to_string(),
                false,
                cx,
            ),
            Load::Ready(_) => {
                let rows = rows.clone();
                gpui::list(self.list_state.clone(), move |index, _window, _cx| {
                    let Some(pr) = rows.get(index) else {
                        return div().into_any_element();
                    };
                    let key = PrKey {
                        owner: pr.repo_owner.clone(),
                        repo: pr.repo_name.clone(),
                        number: pr.number,
                    };
                    let is_last = index + 1 == rows.len();
                    let footer_error = footer_error.clone();
                    let retry = entity.clone();
                    let entity = entity.clone();
                    div()
                        .flex_none()
                        .when(index > 0, |el| el.border_t_1().border_color(theme.border))
                        .child(row(&theme, index, pr, show_repo).on_mouse_down(
                            MouseButton::Left,
                            move |_, _window, cx| {
                                if let Some(view) = entity.upgrade() {
                                    let key = key.clone();
                                    view.update(cx, |this, cx| this.open_detail(key, cx));
                                }
                            },
                        ))
                        .when(is_last && footer_error.is_none() && footer_loading, |el| {
                            el.child(
                                div()
                                    .border_t_1()
                                    .border_color(theme.border)
                                    .child(skeleton_row(theme, 0)),
                            )
                        })
                        .when_some(footer_error.filter(|_| is_last), |el, message| {
                            el.child(
                                div()
                                    .id("pull-requests-more-error")
                                    .px(px(20.0))
                                    .py(px(14.0))
                                    .border_t_1()
                                    .border_color(theme.border)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(theme.danger)
                                            .child(message),
                                    )
                                    .child(
                                        div()
                                            .id("pull-requests-more-retry")
                                            .px(px(12.0))
                                            .h(px(26.0))
                                            .rounded(px(7.0))
                                            .bg(theme.surface)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(theme.overlay))
                                            .text_size(px(12.5))
                                            .text_color(theme.text)
                                            .on_click(move |_, _w, cx| {
                                                if let Some(view) = retry.upgrade() {
                                                    view.update(cx, |this, cx| {
                                                        this.more_error = None;
                                                        this.load_more(cx);
                                                    });
                                                }
                                            })
                                            .child("Retry"),
                                    ),
                            )
                        })
                        .into_any_element()
                })
                .flex_1()
                .min_h_0()
                .into_any_element()
            }
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.header(&theme, cx))
            .child(self.filter_bar(&theme, cx))
            .child(div().h(px(1.0)).w_full().bg(theme.border))
            .child(content)
            .into_any_element()
    }

    fn header(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let theme = *theme;
        div()
            .flex_none()
            .px(px(20.0))
            .pt(px(18.0))
            .pb(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(20.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text)
                    .child("Pull requests"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(260.0))
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.surface)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(app_icon(IconName::Search, 14.0, theme.text_tertiary))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.0))
                                    .child(self.search.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id("pull-requests-refresh")
                            .size(px(32.0))
                            .rounded(px(8.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.overlay))
                            .on_click(cx.listener(|this, _, _window, cx| this.refresh(cx)))
                            .child(app_icon(
                                IconName::Refresh,
                                14.0,
                                if self.refreshing {
                                    theme.accent
                                } else {
                                    theme.text_secondary
                                },
                            )),
                    ),
            )
            .into_any_element()
    }

    fn filter_bar(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let theme = *theme;
        let entity = cx.entity().downgrade();

        // A picker with one choice is noise, so it only appears once a second
        // server is saved.
        let server = (self.servers.len() > 1).then(|| {
            let current = self
                .current_server()
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "Server".to_string());
            let options: Vec<_> = self
                .servers
                .iter()
                .map(|s| {
                    let selected = self.server_id.as_deref() == Some(s.id.as_str());
                    (s.name.clone(), selected, entity.clone(), s.id.clone())
                })
                .collect();
            choice_chip_server(theme, current, &self.menus.server, options)
        });
        let scope = choice_chip(
            theme,
            "pr-filter-scope",
            self.scope.label(),
            &self.menus.scope,
            Scope::ALL
                .iter()
                .map(|&s| {
                    (
                        s.label(),
                        s == self.scope,
                        entity.clone(),
                        move |this: &mut PullRequestsView, cx: &mut Context<PullRequestsView>| {
                            this.set_scope(s, cx)
                        },
                    )
                })
                .collect(),
        );
        let project = (self.scope == Scope::Project).then(|| {
            let current = self
                .project_id
                .as_ref()
                .and_then(|id| self.projects().iter().find(|p| &p.id == id))
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "Project".to_string());
            let options: Vec<_> = self
                .projects()
                .iter()
                .map(|p| {
                    let (id, name) = (p.id.clone(), p.name.clone());
                    let selected = self.project_id.as_deref() == Some(p.id.as_str());
                    (name, selected, entity.clone(), id)
                })
                .collect();
            choice_chip_owned(
                theme,
                "pr-filter-project",
                current,
                &self.menus.project,
                options,
            )
        });
        let state = choice_chip(
            theme,
            "pr-filter-state",
            self.state.label(),
            &self.menus.state,
            StateFilter::ALL
                .iter()
                .map(|&s| {
                    (
                        s.label(),
                        s == self.state,
                        entity.clone(),
                        move |this: &mut PullRequestsView, cx: &mut Context<PullRequestsView>| {
                            this.set_state(s, cx)
                        },
                    )
                })
                .collect(),
        );
        let draft = choice_chip(
            theme,
            "pr-filter-draft",
            self.draft.label(),
            &self.menus.draft,
            DraftFilter::ALL
                .iter()
                .map(|&s| {
                    (
                        s.label(),
                        s == self.draft,
                        entity.clone(),
                        move |this: &mut PullRequestsView, cx: &mut Context<PullRequestsView>| {
                            this.set_draft(s, cx)
                        },
                    )
                })
                .collect(),
        );
        let checks = choice_chip(
            theme,
            "pr-filter-checks",
            self.checks.label(),
            &self.menus.checks,
            ChecksFilter::ALL
                .iter()
                .map(|&s| {
                    (
                        s.label(),
                        s == self.checks,
                        entity.clone(),
                        move |this: &mut PullRequestsView, cx: &mut Context<PullRequestsView>| {
                            this.set_checks(s, cx)
                        },
                    )
                })
                .collect(),
        );
        let review = choice_chip(
            theme,
            "pr-filter-review",
            self.review.label(),
            &self.menus.review,
            ReviewFilter::ALL
                .iter()
                .map(|&s| {
                    (
                        s.label(),
                        s == self.review,
                        entity.clone(),
                        move |this: &mut PullRequestsView, cx: &mut Context<PullRequestsView>| {
                            this.set_review(s, cx)
                        },
                    )
                })
                .collect(),
        );

        div()
            .flex_none()
            .px(px(20.0))
            .pb(px(12.0))
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .children(server)
            .child(scope)
            .children(project)
            .child(state)
            .child(draft)
            .child(checks)
            .child(review)
            .into_any_element()
    }
}

fn row(
    theme: &Theme,
    index: usize,
    pr: &PullRequestSummary,
    show_repo: bool,
) -> gpui::Stateful<gpui::Div> {
    let meta = format!(
        "{}#{} · {} · {}",
        if show_repo {
            format!("{}/{} · ", pr.repo_owner, pr.repo_name)
        } else {
            String::new()
        },
        pr.number,
        pr.author,
        format_commit_time_ago(&pr.updated_at),
    );
    let checks = checks_label(&pr.checks_state)
        .filter(|label| *label != pr.status_label)
        .map(|label| pill(label, checks_color(&pr.checks_state, theme)));
    div()
        .id(("pull-request-row", index))
        .px(px(20.0))
        .py(px(12.0))
        .flex()
        .gap(px(12.0))
        .cursor_pointer()
        .hover(|s| s.bg(theme.overlay))
        .child(div().pt(px(2.0)).child(app_icon(
            IconName::GitPullRequest,
            16.0,
            state_color(pr, theme),
        )))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text)
                        .child(pr.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_tertiary)
                        .truncate()
                        .child(meta),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(!pr.status_label.is_empty(), |el| {
                            el.child(pill(pr.status_label.clone(), status_color(pr, theme)))
                        })
                        .children(checks),
                ),
        )
        .child(div().flex_none().self_end().child(diff_counts(pr, theme)))
}

/// The server chip: same shape as the others, but picking rebinds the whole page.
fn choice_chip_server(
    theme: Theme,
    label: String,
    handle: &ContextMenuHandle,
    options: Vec<(String, bool, gpui::WeakEntity<PullRequestsView>, String)>,
) -> AnyElement {
    let options = std::rc::Rc::new(options);
    dropdown_menu(
        chip_trigger(theme, "pr-filter-server", &label),
        "pr-filter-server",
        handle,
        MenuAlign::BelowLeft,
        move |_| {
            options
                .iter()
                .map(|(name, selected, entity, server_id)| {
                    let (entity, server_id) = (entity.clone(), server_id.clone());
                    MenuItem::new(name.clone(), move |_window, cx| {
                        if let Some(view) = entity.upgrade() {
                            view.update(cx, |this, cx| this.set_server(server_id.clone(), cx));
                        }
                    })
                    .selected(*selected)
                })
                .collect()
        },
    )
}

/// A chip that drops a single-choice menu: the current choice and a chevron.
fn choice_chip<F>(
    theme: Theme,
    id: &'static str,
    label: &str,
    handle: &ContextMenuHandle,
    options: Vec<(&'static str, bool, gpui::WeakEntity<PullRequestsView>, F)>,
) -> AnyElement
where
    F: Fn(&mut PullRequestsView, &mut Context<PullRequestsView>) + Clone + 'static,
{
    let options = std::rc::Rc::new(options);
    dropdown_menu(
        chip_trigger(theme, id, label),
        id,
        handle,
        MenuAlign::BelowLeft,
        move |_| {
            options
                .iter()
                .map(|(label, selected, entity, apply)| {
                    let (entity, apply) = (entity.clone(), apply.clone());
                    MenuItem::new(*label, move |_window, cx| {
                        if let Some(view) = entity.upgrade() {
                            view.update(cx, |this, cx| apply(this, cx));
                        }
                    })
                    .selected(*selected)
                })
                .collect()
        },
    )
}

/// Same chip for options built from data (the project list).
fn choice_chip_owned(
    theme: Theme,
    id: &'static str,
    label: String,
    handle: &ContextMenuHandle,
    options: Vec<(String, bool, gpui::WeakEntity<PullRequestsView>, String)>,
) -> AnyElement {
    let options = std::rc::Rc::new(options);
    dropdown_menu(
        chip_trigger(theme, id, &label),
        id,
        handle,
        MenuAlign::BelowLeft,
        move |_| {
            options
                .iter()
                .map(|(name, selected, entity, project_id)| {
                    let (entity, project_id) = (entity.clone(), project_id.clone());
                    MenuItem::new(name.clone(), move |_window, cx| {
                        if let Some(view) = entity.upgrade() {
                            view.update(cx, |this, cx| this.set_project(project_id.clone(), cx));
                        }
                    })
                    .selected(*selected)
                })
                .collect()
        },
    )
}

fn chip_trigger(theme: Theme, id: &'static str, label: &str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(28.0))
        .pl(px(12.0))
        .pr(px(8.0))
        .rounded_full()
        .bg(theme.surface)
        .flex()
        .items_center()
        .gap(px(4.0))
        .cursor_pointer()
        .hover(|s| s.bg(theme.overlay))
        .text_size(px(12.5))
        .text_color(theme.text_secondary)
        .child(label.to_string())
        .child(app_icon(IconName::ChevronDown, 12.0, theme.text_tertiary))
}

fn notice(
    theme: Theme,
    title: &str,
    message: String,
    retry: bool,
    cx: &mut Context<PullRequestsView>,
) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .child(app_icon(
            IconName::GitPullRequest,
            28.0,
            if retry {
                theme.danger
            } else {
                theme.text_ghost
            },
        ))
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(title.to_string()),
        )
        .child(
            div()
                .max_w(px(420.0))
                .text_size(px(12.5))
                .text_color(theme.text_tertiary)
                .child(message),
        )
        .when(retry, |el| {
            el.child(
                div()
                    .id("pull-requests-retry")
                    .mt(px(6.0))
                    .px(px(14.0))
                    .h(px(30.0))
                    .rounded(px(8.0))
                    .bg(theme.surface)
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.overlay))
                    .text_size(px(13.0))
                    .text_color(theme.text)
                    .on_click(cx.listener(|this, _, _window, cx| this.refresh(cx)))
                    .child("Retry"),
            )
        })
        .into_any_element()
}

/// One placeholder row shaped like a real one. `variant` varies the title width
/// so a stack of them does not look like a pattern.
fn skeleton_row(theme: Theme, variant: usize) -> AnyElement {
    motion::pulse(PULSE_PERIOD, move |phase| {
        let wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
        let color = theme.raised.opacity(0.45 + 0.35 * wave);
        let bar = |w: f32, h: f32, r: f32| div().w(px(w)).h(px(h)).rounded(px(r)).bg(color);
        div()
            .px(px(20.0))
            .py(px(14.0))
            .flex()
            .gap(px(12.0))
            .child(bar(16.0, 16.0, 8.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(bar(420.0 - (variant as f32 % 3.0) * 70.0, 14.0, 5.0))
                    .child(bar(250.0, 11.0, 4.0))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(bar(62.0, 20.0, 10.0))
                            .child(bar(96.0, 20.0, 10.0)),
                    ),
            )
            .into_any_element()
    })
    .into_any_element()
}

/// Placeholder rows shown while the first page of a never-seen list loads.
fn skeleton(theme: Theme) -> AnyElement {
    div()
        .flex_1()
        .overflow_hidden()
        .flex()
        .flex_col()
        .children((0..6).map(|i| {
            div()
                .when(i > 0, |el| el.border_t_1().border_color(theme.border))
                .child(skeleton_row(theme, i))
        }))
        .into_any_element()
}
