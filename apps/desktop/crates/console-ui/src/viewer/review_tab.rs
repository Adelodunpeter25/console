//! "View all" changes review tab: the commit picker, and one row per changed
//! file expanded into an editor diff with the same comment gutter as the full
//! diff tab.
//!
//! Git is the only source. Rows arrive as `ChangesRow` with the status letter
//! already normalised, so this file never sees the old session spellings.

use std::rc::Rc;

use console_core::types::{ChangesRow, GitCommit};
use editor_ui::DiffCommentTarget;
use gpui::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ListState, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div, list, prelude::FluentBuilder, px,
};

use crate::common::ComposerInput;
use crate::markdown::render::MONO_FAMILY;
use crate::primitives::icons::{IconName, app_icon};
use crate::primitives::{base_name, file_type_icon};
use crate::theme::Theme;
use crate::utils::short_parent_dir;
use crate::viewer::diff_viewer::{DiffViewer, EditorDiff, build_editor_diff_sized};

/// Code size and row height of a file diff in this view.
const REVIEW_FONT_SIZE: f32 = 11.0;
const REVIEW_LINE_HEIGHT: f32 = 18.0;
/// Height of a collapsed file row.
const REVIEW_ROW_HEIGHT: f32 = 34.0;
/// How tall the open commit list grows before it scrolls.
const PICKER_LIST_MAX_HEIGHT: f32 = 220.0;

pub type ReviewCommentTargetHandler = Rc<dyn Fn(String, DiffCommentTarget) + 'static>;
pub type ReviewSyncCommentsHandler = Rc<
    dyn Fn(
            String,
            &Entity<editor_ui::DiffView>,
            &std::collections::HashSet<(bool, u32)>,
            &mut Window,
            &mut App,
        ) -> u32
        + 'static,
>;
/// Picking a commit: `None` means the working tree.
pub type ReviewPickCommitHandler = Rc<dyn Fn(Option<String>, &mut Window, &mut App) + 'static>;
pub type ReviewToggleHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct ReviewTab {
    rows: Rc<[ChangesRow]>,
    /// The commit being compared, absent for the working tree.
    commit: Option<String>,
    /// What the chip shows: the commit subject, or "Working tree".
    commit_label: String,
    commits: Rc<[GitCommit]>,
    picker_open: bool,
    query: String,
    /// The app-owned search field, so focus and text survive the per-frame
    /// rebuild the same way the model picker's does.
    search: Option<Entity<ComposerInput>>,
    loading: bool,
    expanded: std::collections::HashSet<String>,
    on_toggle_collapsed: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_comment_target: ReviewCommentTargetHandler,
    sync_comments: ReviewSyncCommentsHandler,
    on_pick_commit: ReviewPickCommitHandler,
    on_toggle_picker: ReviewToggleHandler,
    on_load_more: ReviewToggleHandler,
    list_state: Option<ListState>,
}

impl ReviewTab {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rows: Rc<[ChangesRow]>,
        commit: Option<String>,
        commit_label: String,
        commits: Rc<[GitCommit]>,
        query: String,
        loading: bool,
        expanded: std::collections::HashSet<String>,
        on_toggle_collapsed: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
        on_comment_target: ReviewCommentTargetHandler,
        sync_comments: ReviewSyncCommentsHandler,
        on_pick_commit: ReviewPickCommitHandler,
        on_toggle_picker: ReviewToggleHandler,
        on_load_more: ReviewToggleHandler,
    ) -> Self {
        Self {
            rows,
            commit,
            commit_label,
            commits,
            picker_open: false,
            query,
            search: None,
            loading,
            expanded,
            on_toggle_collapsed,
            on_comment_target,
            sync_comments,
            on_pick_commit,
            on_toggle_picker,
            on_load_more,
            list_state: None,
        }
    }

    pub fn list_state(mut self, list_state: ListState) -> Self {
        self.list_state = Some(list_state);
        self
    }

    pub fn picker_open(mut self, open: bool) -> Self {
        self.picker_open = open;
        self
    }

    pub fn search(mut self, search: Entity<ComposerInput>) -> Self {
        self.search = Some(search);
        self
    }
}

impl RenderOnce for ReviewTab {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let rows = self.rows.clone();
        let total_additions: u32 = rows.iter().map(|c| c.additions).sum();
        let total_deletions: u32 = rows.iter().map(|c| c.deletions).sum();
        let file_count = rows.len();
        let is_worktree = self.commit.is_none();
        // Cloned, not moved: the chip below still reads other fields of self.
        let on_toggle_collapsed = self.on_toggle_collapsed.clone();
        let on_comment_target = self.on_comment_target.clone();
        let sync_comments = self.sync_comments.clone();

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.canvas)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .px(px(12.0))
                    .py(px(8.0))
                    .gap_y(px(6.0))
                    .border_b_1()
                    .border_color(theme.sidebar_border)
                    .child(self.picker_chip(theme))
                    .when(self.picker_open, |el| el.child(self.picker_list(theme)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child(format!(
                                        "{file_count} file{}",
                                        if file_count == 1 { "" } else { "s" }
                                    )),
                            )
                            .when(total_additions > 0, |el| {
                                el.child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_family(MONO_FAMILY)
                                        .text_color(theme.success)
                                        .child(format!("+{total_additions}")),
                                )
                            })
                            .when(total_deletions > 0, |el| {
                                el.child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_family(MONO_FAMILY)
                                        .text_color(theme.danger)
                                        .child(format!("-{total_deletions}")),
                                )
                            }),
                    ),
            )
            .child(if rows.is_empty() {
                div()
                    .id("changes-review-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .py(px(48.0))
                            .text_size(px(12.0))
                            .text_color(theme.text_tertiary)
                            .child(if is_worktree {
                                "No uncommitted changes"
                            } else {
                                "Nothing changed in this commit"
                            }),
                    )
                    .into_any_element()
            } else if let Some(list_state) = self.list_state {
                let expanded = Rc::new(self.expanded);
                let on_toggle_collapsed = on_toggle_collapsed.clone();
                let on_comment_target = on_comment_target.clone();
                let sync_comments = sync_comments.clone();

                div()
                    .id("changes-review-scroll")
                    .flex_1()
                    .min_h_0()
                    .size_full()
                    .child({
                        let list_state = list_state.clone();
                        list(list_state.clone(), move |ix, window, cx| {
                            let entry = &rows[ix];
                            let is_collapsed = !expanded.contains(&entry.path);
                            render_review_entry(
                                ix,
                                entry,
                                is_collapsed,
                                Some(&list_state),
                                &on_toggle_collapsed,
                                &on_comment_target,
                                &sync_comments,
                                window,
                                cx,
                            )
                        })
                        .size_full()
                    })
                    .into_any_element()
            } else {
                let expanded = Rc::new(self.expanded);
                let on_toggle_collapsed = on_toggle_collapsed.clone();
                let on_comment_target = on_comment_target.clone();
                let sync_comments = sync_comments.clone();
                div()
                    .id("changes-review-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .children(rows.iter().enumerate().map(|(ix, entry)| {
                                let is_collapsed = !expanded.contains(&entry.path);
                                render_review_entry(
                                    ix,
                                    entry,
                                    is_collapsed,
                                    None,
                                    &on_toggle_collapsed,
                                    &on_comment_target,
                                    &sync_comments,
                                    window,
                                    cx,
                                )
                            })),
                    )
                    .into_any_element()
            })
    }
}

impl ReviewTab {
    /// The chip naming what is being compared, which opens the picker.
    ///
    /// No chevron: the bordered field already reads as a control, and an arrow
    /// on top of that only added noise.
    fn picker_chip(&self, theme: Theme) -> impl IntoElement {
        let on_toggle = self.on_toggle_picker.clone();
        let icon = if self.commit.is_none() {
            IconName::FileDiff
        } else {
            IconName::GitCommitHorizontal
        };
        div()
            .id("commit-picker-chip")
            .flex()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .rounded(px(8.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .px(px(10.0))
            .py(px(7.0))
            .cursor_pointer()
            .child(app_icon(icon, 14.0, theme.text_secondary))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.0))
                    .text_color(theme.text)
                    .child(self.commit_label.clone()),
            )
            .on_click(move |_, window, cx| on_toggle(window, cx))
    }

    /// The open commit list: the search field, then the filtered history.
    ///
    /// The working tree sits first and is hidden while a query is active: it is
    /// a source, not a commit, so filtering it away would be confusing.
    fn picker_list(&self, theme: Theme) -> impl IntoElement {
        let q = self.query.trim().to_lowercase();
        let mut entries: Vec<(Option<String>, String, String, bool)> = Vec::new();
        if q.is_empty() {
            entries.push((
                None,
                "Working tree".to_string(),
                "Uncommitted changes".to_string(),
                self.commit.is_none(),
            ));
        }
        for commit in self.commits.iter() {
            if !q.is_empty()
                && !commit.subject.to_lowercase().contains(&q)
                && !commit.author.to_lowercase().contains(&q)
                && !commit.short_sha.starts_with(&q)
            {
                continue;
            }
            entries.push((
                Some(commit.sha.clone()),
                commit.subject.clone(),
                format!("{} · {}", commit.short_sha, commit.author),
                self.commit.as_deref() == Some(commit.sha.as_str()),
            ));
        }

        let on_pick = self.on_pick_commit.clone();
        let on_load_more = self.on_load_more.clone();
        let empty = entries.is_empty();

        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_y(px(4.0))
            .child(
                div()
                    .flex_none()
                    .h(px(30.0))
                    .px(px(8.0))
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(theme.border_strong)
                    .bg(theme.inset)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(app_icon(IconName::Search, 13.0, theme.text_ghost))
                    .child(div().flex_1().min_w_0().children(self.search.clone())),
            )
            .child(
                div()
                    .id("commit-picker-list")
                    .max_h(px(PICKER_LIST_MAX_HEIGHT))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_y(px(2.0))
                    .children(entries.into_iter().enumerate().map(
                        |(ix, (sha, subject, subtitle, selected))| {
                            let on_pick = on_pick.clone();
                            let mut row = div()
                                .id(gpui::ElementId::Name(format!("commit-opt-{ix}").into()))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .child(div().w(px(12.0)).flex_none().when(selected, |el| {
                                    el.child(app_icon(IconName::Check, 11.0, theme.accent))
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(theme.text)
                                                .child(subject),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(theme.text_tertiary)
                                                .child(subtitle),
                                        ),
                                );
                            if selected {
                                row = row.bg(theme.overlay);
                            }
                            row.on_click(move |_, window, cx| {
                                on_pick(sha.clone(), window, cx);
                            })
                            .into_any_element()
                        },
                    ))
                    .when(self.loading, |el| {
                        el.child(
                            div()
                                .flex()
                                .justify_center()
                                .py(px(16.0))
                                .text_size(px(11.0))
                                .text_color(theme.text_tertiary)
                                .child("Loading commits…"),
                        )
                    })
                    .when(!self.loading && empty, |el| {
                        el.child(
                            div()
                                .flex()
                                .justify_center()
                                .py(px(16.0))
                                .text_size(px(11.0))
                                .text_color(theme.text_tertiary)
                                .child("No commits match"),
                        )
                    }),
            )
            .child(
                div()
                    .id("commit-picker-more")
                    .flex()
                    .justify_center()
                    .py(px(6.0))
                    .text_size(px(11.0))
                    .text_color(theme.text_secondary)
                    .cursor_pointer()
                    .child("Load more commits")
                    .on_click(move |_, window, cx| on_load_more(window, cx)),
            )
    }
}

#[allow(clippy::too_many_arguments)]
fn render_review_entry(
    _ix: usize,
    entry: &ChangesRow,
    is_collapsed: bool,
    _list_state: Option<&ListState>,
    on_toggle_collapsed: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_comment_target: &ReviewCommentTargetHandler,
    sync_comments: &ReviewSyncCommentsHandler,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    let theme = Theme::current(cx);
    let file_name = base_name(&entry.path);
    let short_dir = short_parent_dir(&entry.path);
    let path_for_toggle = entry.path.clone();
    let on_toggle_collapsed = on_toggle_collapsed.clone();
    // The row's status is already normalised to git's letters by the
    // `git_change_rows` boundary, so there is one vocabulary here.
    let (status_label, status_color) = match entry.status {
        "M" => ("M", theme.warning),
        "A" => ("A", theme.success),
        "D" => ("D", theme.danger),
        "R" => ("R", theme.text_secondary),
        _ => ("?", theme.text_tertiary),
    };
    let additions = entry.additions;
    let deletions = entry.deletions;

    // One cached editor diff view per file. The key carries the row's update
    // time and diff length, so a changed diff builds a fresh view.
    let editor_diff: Option<EditorDiff> = if is_collapsed {
        None
    } else {
        entry
            .diff_text
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .map(|text| {
                // The key carries the counts and the status, so a row whose
                // diff changed builds a fresh view instead of reusing one.
                let key = format!(
                    "review-diff-{}-{}-{}-{}-{}",
                    entry.path,
                    entry.status,
                    entry.additions,
                    entry.deletions,
                    text.len()
                );
                let comment_path = entry.path.clone();
                let comment_handler = on_comment_target.clone();
                let state =
                    window.use_keyed_state(gpui::ElementId::Name(key.into()), cx, |_, cx| {
                        let diff = build_editor_diff_sized(
                            text,
                            &entry.path,
                            &theme,
                            REVIEW_FONT_SIZE,
                            REVIEW_LINE_HEIGHT,
                            cx,
                        );
                        diff.view.update(cx, |view, _| {
                            view.on_comment_target(move |target| {
                                comment_handler(comment_path.clone(), target);
                            });
                        });
                        diff
                    });
                state.read(cx).clone()
            })
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id(gpui::ElementId::Name(
                    format!("review-header-{}", entry.path).into(),
                ))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(14.0))
                .h(px(REVIEW_ROW_HEIGHT))
                .flex_none()
                .cursor_pointer()
                .hover(|s| s.bg(theme.overlay))
                .on_click(move |_, window, cx| {
                    (on_toggle_collapsed)(path_for_toggle.clone(), window, cx);
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w_0()
                        .flex_1()
                        .child(app_icon(
                            if is_collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            },
                            11.0,
                            theme.text_tertiary,
                        ))
                        .child(file_type_icon(&entry.path, 14.0))
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(6.0))
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text)
                                        .child(file_name.to_string()),
                                )
                                .when(!short_dir.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .truncate()
                                            .min_w_0()
                                            .flex_1()
                                            .text_size(px(10.0))
                                            .font_family(MONO_FAMILY)
                                            .text_color(theme.text_tertiary)
                                            .child(short_dir),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(8.0))
                        // Zeroes are reported rather than omitted: a pure rename
                        // has no counts, and a row with no numbers reads as
                        // "not loaded" rather than "unchanged".
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_family(MONO_FAMILY)
                                .text_color(theme.success)
                                .child(format!("+{additions}")),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_family(MONO_FAMILY)
                                .text_color(theme.danger)
                                .child(format!("-{deletions}")),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(18.0))
                                .h(px(18.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(status_color)
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(status_color)
                                .child(status_label),
                        ),
                ),
        )
        .when(!is_collapsed && editor_diff.is_none(), |el| {
            // Expanded before the patch arrived: say so rather than leaving an
            // expanded header with nothing under it, which reads as broken.
            el.child(
                div()
                    .px(px(14.0))
                    .py(px(6.0))
                    .text_size(px(11.0))
                    .text_color(theme.text_tertiary)
                    .child("Loading patch…"),
            )
        })
        .when_some(editor_diff, |el, diff| {
            let overlay_rows = sync_comments(
                entry.path.clone(),
                &diff.view,
                &diff.commentable_lines,
                window,
                cx,
            );
            let height =
                (diff.line_count + overlay_rows as usize) as f32 * REVIEW_LINE_HEIGHT + 8.0;
            el.child(
                div()
                    .id(gpui::ElementId::Name(
                        format!("review-diff-box-{}", entry.path).into(),
                    ))
                    .w_full()
                    .h(px(height))
                    .overflow_hidden()
                    .child(DiffViewer::new(diff.view)),
            )
        })
        .into_any_element()
}
