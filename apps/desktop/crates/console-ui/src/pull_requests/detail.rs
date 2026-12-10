use console_core::types::{PullRequestCheck, PullRequestDetail, PullRequestFile};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::list::{pill, state_color};
use super::view::{DetailState, DetailTab, FileDiff, Load, PrKey, PullRequestsView, TimelineEntry};
use crate::markdown::render::{
    Ctx, MONO_FAMILY, MarkdownView, Metrics, Palette, TranscriptSelection, markdown,
};
use crate::primitives::menu::{MenuAlign, MenuItem, dropdown_menu};
use crate::primitives::{IconName, app_icon, file_type_icon};
use crate::theme::Theme;
use crate::utils::time::format_commit_time_ago;
use crate::viewer::diff_viewer::{build_editor_diff_capped, file_diff_block};

const DIFF_MAX_HEIGHT: f32 = 460.0;
/// A diff longer than this is cut: building the editor view is linear in lines,
/// and nobody reviews a 40,000-line diff inline.
const DIFF_MAX_LINES: usize = 1500;

impl PullRequestsView {
    pub(super) fn open_detail(&mut self, key: PrKey, cx: &mut Context<Self>) {
        self.detail = Some(DetailState {
            key: key.clone(),
            detail: Load::Loading,
            files: Load::Loading,
            tab: DetailTab::Summary,
            open_file: None,
            diffs: Default::default(),
            merging: false,
            merge_error: None,
            merged: false,
            body_md: None,
            timeline: Vec::new(),
            files_list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(240.0)),
        });
        self.fetch_detail(cx);
        cx.notify();
    }

    pub(super) fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.detail = None;
        cx.notify();
    }

    fn fetch_detail(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &self.detail else { return };
        let key = state.key.clone();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let detail = client
                .pull_requests
                .detail(&key.owner, &key.repo, key.number)
                .await;
            let files = client
                .pull_requests
                .files(&key.owner, &key.repo, key.number)
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(state) = this.detail.as_mut().filter(|s| s.key == key) {
                    state.detail = match detail {
                        Ok(d) => {
                            state.body_md = parsed(&d.body);
                            state.timeline = timeline_entries(&d);
                            Load::Ready(d)
                        }
                        Err(e) => Load::Failed(e.to_string()),
                    };
                    state.files = match files {
                        Ok(f) => {
                            state.files_list.reset(f.len());
                            Load::Ready(f)
                        }
                        Err(e) => Load::Failed(e.to_string()),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn toggle_file(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(state) = self.detail.as_mut() else {
            return;
        };
        if state.open_file.as_deref() == Some(path.as_str()) {
            state.open_file = None;
            cx.notify();
            return;
        }
        state.open_file = Some(path.clone());
        if !state.diffs.contains_key(&path) {
            state.diffs.insert(path.clone(), FileDiff::Loading);
            let key = state.key.clone();
            let client = self.client.clone();
            cx.spawn(async move |this, cx| {
                let result = client
                    .pull_requests
                    .file_diff(&key.owner, &key.repo, key.number, &path)
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let theme = Theme::current(cx);
                    let diff = match result {
                        Ok(r) if r.too_large => FileDiff::TooLarge,
                        Ok(r) => {
                            let (diff, total) = build_editor_diff_capped(
                                &r.diff,
                                &path,
                                &theme,
                                DIFF_MAX_LINES,
                                cx,
                            );
                            FileDiff::Ready(diff, (total > DIFF_MAX_LINES).then_some(total))
                        }
                        Err(e) => FileDiff::Failed(e.to_string()),
                    };
                    if let Some(state) = this.detail.as_mut().filter(|s| s.key == key) {
                        if let Load::Ready(files) = &state.files
                            && let Some(ix) = files.iter().position(|f| f.filename == path)
                        {
                            state.files_list.splice(ix..ix + 1, 1);
                        }
                        state.diffs.insert(path, diff);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn merge(&mut self, method: String, cx: &mut Context<Self>) {
        let Some(state) = self.detail.as_mut() else {
            return;
        };
        let Load::Ready(detail) = &state.detail else {
            return;
        };
        if state.merging {
            return;
        }
        let head = detail.head_ref_oid.clone();
        let key = state.key.clone();
        state.merging = true;
        state.merge_error = None;
        let client = self.client.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = client
                .pull_requests
                .merge(&key.owner, &key.repo, key.number, &method, &head)
                .await;
            let _ = this.update(cx, |this, cx| {
                let merged = result.is_ok();
                if let Some(state) = this.detail.as_mut().filter(|s| s.key == key) {
                    state.merging = false;
                    match result {
                        Ok(_) => state.merged = true,
                        Err(e) => state.merge_error = Some(e.to_string()),
                    }
                }
                if merged {
                    this.fetch_detail(cx);
                    this.reload(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_detail(
        &mut self,
        theme: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *theme;
        let entity = cx.entity().downgrade();
        let Some(state) = &self.detail else {
            return div().into_any_element();
        };
        let key = state.key.clone();
        let tab = state.tab;

        let back = div()
            .id("pull-request-back")
            .h(px(28.0))
            .pl(px(6.0))
            .pr(px(10.0))
            .rounded(px(7.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .cursor_pointer()
            .hover(|s| s.bg(theme.overlay))
            .text_size(px(12.5))
            .text_color(theme.text_secondary)
            .on_click(cx.listener(|this, _, _w, cx| this.close_detail(cx)))
            .child(app_icon(IconName::ChevronLeft, 14.0, theme.text_secondary))
            .child("Pull requests");

        let tabs = div().flex().gap(px(4.0)).children(
            [
                (DetailTab::Summary, "Summary"),
                (DetailTab::Timeline, "Timeline"),
                (DetailTab::Code, "Code"),
            ]
            .map(|(value, label)| {
                let active = tab == value;
                div()
                    .id(label)
                    .px(px(12.0))
                    .h(px(28.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(13.0))
                    .text_color(if active {
                        theme.text
                    } else {
                        theme.text_tertiary
                    })
                    .when(active, |el| el.bg(theme.surface))
                    .hover(|s| s.bg(theme.overlay))
                    .on_click(cx.listener(move |this, _, _w, cx| {
                        if let Some(state) = this.detail.as_mut() {
                            state.tab = value;
                        }
                        cx.notify();
                    }))
                    .child(label)
            }),
        );

        let mut external: Option<AnyElement> = None;
        let mut merge_control: Option<AnyElement> = None;
        if let Load::Ready(detail) = &state.detail {
            if let Some(url) = detail
                .summary
                .as_ref()
                .map(|s| s.url.clone())
                .filter(|u| !u.is_empty())
            {
                external = Some(
                    div()
                        .id("pull-request-external")
                        .size(px(28.0))
                        .rounded(px(7.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.overlay))
                        .on_click(move |_, _w, cx| cx.open_url(&url))
                        .child(app_icon(IconName::ExternalLink, 14.0, theme.text_secondary))
                        .into_any_element(),
                );
            }
            let open = detail.summary.as_ref().is_some_and(|s| s.state == "open");
            if open && !state.merged {
                merge_control =
                    Some(self.merge_control(&theme, detail, state.merging, entity.clone()));
            }
        }

        let body: AnyElement = match &state.detail {
            Load::Loading => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .text_color(theme.text_tertiary)
                .child("Loading pull request…")
                .into_any_element(),
            Load::Failed(message) => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .text_color(theme.danger)
                .child(message.clone())
                .into_any_element(),
            Load::Ready(detail) => match tab {
                DetailTab::Summary => summary_tab(&theme, detail, state),
                DetailTab::Timeline => timeline_tab(&theme, state),
                DetailTab::Code => self.code_tab(&theme, state, cx),
            },
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px(px(14.0))
                    .pt(px(14.0))
                    .pb(px(8.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div().flex().items_center().gap(px(12.0)).child(back).child(
                            div()
                                .text_size(px(13.0))
                                .text_color(theme.text_tertiary)
                                .child(format!("{}/{} #{}", key.owner, key.repo, key.number)),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .children(external)
                            .children(merge_control),
                    ),
            )
            .child(div().px(px(14.0)).pb(px(10.0)).child(tabs))
            .child(div().h(px(1.0)).w_full().bg(theme.border))
            .children(state.merge_error.as_ref().map(|e| {
                div()
                    .px(px(20.0))
                    .py(px(8.0))
                    .text_size(px(12.5))
                    .text_color(theme.danger)
                    .child(e.clone())
            }))
            .child(body)
            .into_any_element()
    }

    fn merge_control(
        &self,
        theme: &Theme,
        detail: &PullRequestDetail,
        merging: bool,
        entity: gpui::WeakEntity<PullRequestsView>,
    ) -> AnyElement {
        let theme = *theme;
        let ready = detail.merge_state == "ready" && !detail.allowed_merge_methods.is_empty();
        let label = match (merging, detail.merge_state.as_str()) {
            (true, _) => "Merging…",
            (_, "draft") => "Draft",
            (_, "checking") => "Checking…",
            (_, "ready") => "Merge",
            _ => "Cannot merge",
        };
        let blocker =
            (!ready && !detail.merge_blocker.is_empty()).then(|| detail.merge_blocker.clone());
        let methods = detail.allowed_merge_methods.clone();
        let trigger = div()
            .id("pull-request-merge")
            .h(px(28.0))
            .px(px(12.0))
            .rounded(px(7.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(13.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .when(ready && !merging, |el| {
                el.bg(theme.inverse)
                    .text_color(theme.on_inverse)
                    .cursor_pointer()
            })
            .when(!ready || merging, |el| {
                el.bg(theme.surface).text_color(theme.text_ghost)
            })
            .child(app_icon(
                IconName::GitBranch,
                13.0,
                if ready && !merging {
                    theme.on_inverse
                } else {
                    theme.text_ghost
                },
            ))
            .child(label);
        let menu: AnyElement = if ready && !merging {
            dropdown_menu(
                trigger,
                "pull-request-merge-menu",
                &self.menus.merge,
                MenuAlign::BelowRight,
                move |_| {
                    methods
                        .iter()
                        .map(|method| {
                            let (entity, method) = (entity.clone(), method.clone());
                            let label = match method.as_str() {
                                "squash" => "Squash and merge",
                                "rebase" => "Rebase and merge",
                                _ => "Create a merge commit",
                            };
                            MenuItem::new(label, move |_w, cx| {
                                if let Some(view) = entity.upgrade() {
                                    let method = method.clone();
                                    view.update(cx, |this, cx| this.merge(method, cx));
                                }
                            })
                        })
                        .collect()
                },
            )
        } else {
            trigger.into_any_element()
        };
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .children(blocker.map(|b| div().text_size(px(12.0)).text_color(theme.warning).child(b)))
            .child(menu)
            .into_any_element()
    }

    fn code_tab(&self, theme: &Theme, state: &DetailState, cx: &mut Context<Self>) -> AnyElement {
        let theme = *theme;
        let files = match &state.files {
            Load::Loading => return centered(theme, "Loading files…", false),
            Load::Failed(message) => return centered(theme, message, true),
            Load::Ready(files) if files.is_empty() => {
                return centered(theme, "No changed files", false);
            }
            Load::Ready(files) => files,
        };
        // The list builds rows later, outside this render, so what it needs is
        // snapshotted here rather than read back from the view (which is
        // borrowed for the whole of this render).
        let rows: std::rc::Rc<Vec<FileRow>> = std::rc::Rc::new(
            files
                .iter()
                .map(|file| FileRow {
                    file: file.clone(),
                    open: state.open_file.as_deref() == Some(file.filename.as_str()),
                    diff: state.diffs.get(&file.filename).map(FileDiff::snapshot),
                })
                .collect(),
        );
        let entity = cx.entity().downgrade();
        gpui::list(state.files_list.clone(), move |index, _window, _cx| {
            let Some(row) = rows.get(index) else {
                return div().into_any_element();
            };
            div()
                .px(px(20.0))
                .pb(px(8.0))
                .when(index == 0, |el| el.pt(px(14.0)))
                .child(file_card(&theme, index, row, entity.clone()))
                .into_any_element()
        })
        .flex_1()
        .min_h_0()
        .into_any_element()
    }
}

/// What one changed-file row needs to draw, copied out of the detail state.
struct FileRow {
    file: PullRequestFile,
    open: bool,
    diff: Option<FileDiff>,
}

impl FileDiff {
    fn snapshot(&self) -> FileDiff {
        match self {
            FileDiff::Loading => FileDiff::Loading,
            FileDiff::Ready(diff, cut) => FileDiff::Ready(diff.clone(), *cut),
            FileDiff::TooLarge => FileDiff::TooLarge,
            FileDiff::Failed(message) => FileDiff::Failed(message.clone()),
        }
    }
}

fn file_card(
    theme: &Theme,
    index: usize,
    row: &FileRow,
    entity: gpui::WeakEntity<PullRequestsView>,
) -> AnyElement {
    let file = &row.file;
    let open = row.open;
    let path = file.filename.clone();
    let body = open.then(|| match &row.diff {
        Some(FileDiff::Ready(diff, cut)) => div()
            .px(px(10.0))
            .pb(px(10.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(file_diff_block(
                "",
                file.additions.unwrap_or(0) as usize,
                file.deletions.unwrap_or(0) as usize,
                diff.clone(),
                DIFF_MAX_HEIGHT,
                theme,
            ))
            .children(cut.map(|total| {
                div()
                    .text_size(px(12.0))
                    .text_color(theme.text_tertiary)
                    .child(format!(
                        "Showing the first {DIFF_MAX_LINES} of {total} lines. Open on GitHub for the rest."
                    ))
            }))
            .into_any_element(),
        Some(FileDiff::TooLarge) => note(theme, "This diff is too large to show here.", false),
        Some(FileDiff::Failed(message)) => note(theme, message, true),
        _ => note(theme, "Loading…", false),
    });
    div()
        .flex_none()
        .rounded(px(8.0))
        .bg(theme.surface)
        .flex()
        .flex_col()
        .child(
            div()
                .id(("pull-request-file", index))
                .px(px(12.0))
                .py(px(10.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|s| s.bg(theme.overlay))
                .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                    if let Some(view) = entity.upgrade() {
                        let path = path.clone();
                        view.update(cx, |this, cx| this.toggle_file(path, cx));
                    }
                })
                .child(app_icon(
                    if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    },
                    13.0,
                    theme.text_tertiary,
                ))
                .child(file_type_icon(&file.filename, 13.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(MONO_FAMILY)
                        .text_size(px(12.0))
                        .text_color(theme.text)
                        .child(file.filename.clone()),
                )
                .children(file.additions.map(|n| {
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.success)
                        .child(format!("+{n}"))
                }))
                .children(file.deletions.map(|n| {
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.danger)
                        .child(format!("-{n}"))
                })),
        )
        .children(body)
        .into_any_element()
}

/// Parse markdown once; `None` for an empty body.
fn parsed(text: &str) -> Option<std::rc::Rc<MarkdownView>> {
    if text.trim().is_empty() {
        return None;
    }
    let mut view = MarkdownView::new();
    view.set_text(text, false);
    Some(std::rc::Rc::new(view))
}

fn render_parsed(view: &MarkdownView, id: &str, theme: &Theme) -> AnyElement {
    let palette = Palette::from_theme(theme);
    let ctx = Ctx::new(id, &palette, Metrics::BODY, TranscriptSelection::default());
    markdown(view, &ctx).unwrap_or_else(|| div().into_any_element())
}

fn timeline_entries(detail: &PullRequestDetail) -> Vec<TimelineEntry> {
    let mut entries: Vec<TimelineEntry> = detail
        .reviews
        .iter()
        .filter(|r| !r.body.is_empty() || r.state != "COMMENTED")
        .map(|r| TimelineEntry {
            author: r.author.clone(),
            verb: review_label(&r.state).to_string(),
            at: r.submitted_at.clone(),
            body: parsed(&r.body),
        })
        .chain(detail.comments.iter().map(|c| TimelineEntry {
            author: c.author.clone(),
            verb: "commented".to_string(),
            at: c.created_at.clone(),
            body: parsed(&c.body),
        }))
        .collect();
    entries.sort_by(|a, b| a.at.cmp(&b.at));
    entries
}

fn note(theme: &Theme, text: &str, error: bool) -> AnyElement {
    div()
        .px(px(14.0))
        .pb(px(12.0))
        .text_size(px(12.5))
        .text_color(if error {
            theme.danger
        } else {
            theme.text_tertiary
        })
        .child(text.to_string())
        .into_any_element()
}

fn centered(theme: Theme, text: &str, error: bool) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.0))
        .text_color(if error {
            theme.danger
        } else {
            theme.text_tertiary
        })
        .child(text.to_string())
        .into_any_element()
}

fn summary_tab(theme: &Theme, detail: &PullRequestDetail, state: &DetailState) -> AnyElement {
    let theme = *theme;
    let Some(summary) = &detail.summary else {
        return centered(theme, "No summary", true);
    };
    let merged = state.merged || summary.state == "merged";
    let state_label = if merged {
        "Merged".to_string()
    } else {
        let mut s = summary.state.clone();
        if let Some(first) = s.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        s
    };
    let state_tint = if merged {
        gpui::rgb(0xB583E8).into()
    } else {
        state_color(summary, &theme)
    };

    let prop = |label: &str, value: AnyElement| {
        div()
            .flex()
            .gap(px(12.0))
            .child(
                div()
                    .w(px(90.0))
                    .flex_none()
                    .text_size(px(13.0))
                    .text_color(theme.text_tertiary)
                    .child(label.to_string()),
            )
            .child(div().flex_1().min_w_0().child(value))
    };
    let text = |s: String, color| {
        div()
            .text_size(px(13.0))
            .text_color(color)
            .child(s)
            .into_any_element()
    };

    let reviews: AnyElement = if detail.reviews.is_empty() {
        text("No reviews yet".into(), theme.text_tertiary)
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .children(detail.reviews.iter().map(|r| {
                let (label, color) = review_style(&r.state, &theme);
                div()
                    .text_size(px(13.0))
                    .text_color(color)
                    .child(format!("{} · {}", r.author, label))
            }))
            .into_any_element()
    };

    div()
        .id("pull-request-summary")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(20.0))
        .py(px(18.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .text_size(px(22.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme.text)
                .child(summary.title.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(pill(state_label, state_tint))
                .when(!summary.status_label.is_empty(), |el| {
                    el.child(pill(summary.status_label.clone(), theme.text_secondary))
                })
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(theme.text_tertiary)
                        .child(format!(
                            "{} · {}",
                            summary.author,
                            format_commit_time_ago(&summary.updated_at)
                        )),
                ),
        )
        .child(
            div()
                .p(px(16.0))
                .rounded(px(10.0))
                .bg(theme.surface)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(prop(
                    "Branch",
                    div()
                        .font_family(MONO_FAMILY)
                        .text_size(px(12.5))
                        .text_color(theme.text)
                        .child(format!(
                            "{} → {}",
                            summary.head_ref_name, summary.base_ref_name
                        ))
                        .into_any_element(),
                ))
                .child(prop(
                    "Changes",
                    div()
                        .flex()
                        .gap(px(8.0))
                        .text_size(px(13.0))
                        .child(
                            div()
                                .text_color(theme.success)
                                .child(format!("+{}", summary.additions.unwrap_or(0))),
                        )
                        .child(
                            div()
                                .text_color(theme.danger)
                                .child(format!("-{}", summary.deletions.unwrap_or(0))),
                        )
                        .child(
                            div()
                                .text_color(theme.text_tertiary)
                                .child(format!("{} files", summary.changed_files)),
                        )
                        .into_any_element(),
                ))
                .child(prop("Reviews", reviews))
                .child(prop(
                    "Comments",
                    text(
                        format!(
                            "{}{}",
                            detail.comments.len(),
                            if detail.comments_has_more { "+" } else { "" }
                        ),
                        theme.text,
                    ),
                )),
        )
        .when(!detail.checks.is_empty(), |el| {
            el.child(
                div()
                    .rounded(px(10.0))
                    .bg(theme.surface)
                    .flex()
                    .flex_col()
                    .children(
                        detail
                            .checks
                            .iter()
                            .enumerate()
                            .map(|(i, c)| check_row(&theme, i, c)),
                    ),
            )
        })
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text_secondary)
                .child("Description"),
        )
        .child(match &state.body_md {
            Some(view) => render_parsed(view, "pr-body", &theme),
            None => div()
                .text_size(px(14.0))
                .text_color(theme.text_tertiary)
                .child("No description provided.")
                .into_any_element(),
        })
        .into_any_element()
}

fn check_row(theme: &Theme, index: usize, check: &PullRequestCheck) -> AnyElement {
    let outcome = if check.conclusion.is_empty() {
        &check.status
    } else {
        &check.conclusion
    };
    let color = match outcome.as_str() {
        "success" => theme.success,
        "failure" | "timed_out" | "cancelled" => theme.danger,
        "completed" | "skipped" | "neutral" => theme.text_tertiary,
        _ => theme.warning,
    };
    div()
        .px(px(16.0))
        .py(px(11.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .when(index > 0, |el| el.border_t_1().border_color(theme.border))
        .child(div().size(px(9.0)).rounded_full().bg(color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .text_color(theme.text)
                .child(check.name.clone()),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text_tertiary)
                .child(outcome.replace('_', " ")),
        )
        .into_any_element()
}

fn review_label(state: &str) -> &'static str {
    match state {
        "APPROVED" => "Approved",
        "CHANGES_REQUESTED" => "Changes requested",
        "COMMENTED" => "Commented",
        "DISMISSED" => "Dismissed",
        _ => "Pending",
    }
}

fn review_style(state: &str, theme: &Theme) -> (&'static str, gpui::Hsla) {
    let color = match state {
        "APPROVED" => theme.success,
        "CHANGES_REQUESTED" => theme.danger,
        _ => theme.text_secondary,
    };
    (review_label(state), color)
}

fn timeline_tab(theme: &Theme, state: &DetailState) -> AnyElement {
    let theme = *theme;
    if state.timeline.is_empty() {
        return centered(theme, "No activity yet", false);
    }
    div()
        .id("pull-request-timeline")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(20.0))
        .py(px(16.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .children(state.timeline.iter().enumerate().map(|(index, e)| {
            div()
                .flex_none()
                .p(px(14.0))
                .rounded(px(10.0))
                .bg(theme.surface)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.text)
                                .child(e.author.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_tertiary)
                                .child(format!("{} · {}", e.verb, format_commit_time_ago(&e.at))),
                        ),
                )
                .children(
                    e.body
                        .as_ref()
                        .map(|view| render_parsed(view, &format!("pr-timeline-{index}"), &theme)),
                )
        }))
        .into_any_element()
}
