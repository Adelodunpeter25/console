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
    AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement, ListState, ParentElement,
    RenderOnce, StatefulInteractiveElement, Styled, Window, canvas, div, list,
    prelude::FluentBuilder, px,
};

use crate::primitives::{ContextMenuHandle, MenuAlign};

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
/// How tall the open commit list is before it scrolls.
const PICKER_LIST_MAX_HEIGHT: f32 = 260.0;
/// Width of the commit panel, matched to the chip it hangs under.
const PICKER_PANEL_WIDTH: f32 = 340.0;
/// How far from the end (in pixels) the list asks for the next page.
const PICKER_PAGE_THRESHOLD: f32 = 48.0;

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
/// Asking for the next page of history, reported with whether a search is
/// active so the caller can page a filtered list instead of appending. Takes no
/// window: paging only starts a fetch, and a window is not available where the
/// scroll position is read.
pub type ReviewLoadMoreHandler = Rc<dyn Fn(bool, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct ReviewTab {
    rows: Rc<[ChangesRow]>,
    /// The commit being compared, absent for the working tree.
    commit: Option<String>,
    /// What the chip shows: the commit subject, or "Working tree".
    commit_label: String,
    commits: Rc<[GitCommit]>,
    /// The app-owned search field, so focus and text survive the per-frame
    /// rebuild the same way the model picker's does.
    search: Entity<ComposerInput>,
    /// The picker's open state and scroll position, held by the app so both
    /// survive the per-frame rebuild of this view.
    menu: ContextMenuHandle,
    /// False once history has run out, so the list stops asking for pages.
    has_more: bool,
    loading: bool,
    expanded: std::collections::HashSet<String>,
    on_toggle_collapsed: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_comment_target: ReviewCommentTargetHandler,
    sync_comments: ReviewSyncCommentsHandler,
    on_pick_commit: ReviewPickCommitHandler,
    on_load_more: ReviewLoadMoreHandler,
    list_state: Option<ListState>,
}

impl ReviewTab {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rows: Rc<[ChangesRow]>,
        commit: Option<String>,
        commit_label: String,
        commits: Rc<[GitCommit]>,
        search: Entity<ComposerInput>,
        menu: ContextMenuHandle,
        has_more: bool,
        loading: bool,
        expanded: std::collections::HashSet<String>,
        on_toggle_collapsed: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
        on_comment_target: ReviewCommentTargetHandler,
        sync_comments: ReviewSyncCommentsHandler,
        on_pick_commit: ReviewPickCommitHandler,
        on_load_more: ReviewLoadMoreHandler,
    ) -> Self {
        Self {
            rows,
            commit,
            commit_label,
            commits,
            search,
            menu,
            has_more,
            loading,
            expanded,
            on_toggle_collapsed,
            on_comment_target,
            sync_comments,
            on_pick_commit,
            on_load_more,
            list_state: None,
        }
    }

    pub fn list_state(mut self, list_state: ListState) -> Self {
        self.list_state = Some(list_state);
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
    /// A popover rather than a menu: the list carries its own search field, and
    /// a menu cannot hold one (it takes focus for keyboard navigation). The
    /// arrow is back because this opens a panel beneath the chip, which is what
    /// the shape says.
    fn picker_chip(&self, theme: Theme) -> impl IntoElement {
        let icon = if self.commit.is_none() {
            IconName::FileDiff
        } else {
            IconName::GitCommitHorizontal
        };
        let trigger = div()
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
            .hover(|s| s.border_color(theme.border_strong))
            .child(app_icon(icon, 14.0, theme.text_secondary))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(12.0))
                    .text_color(theme.text)
                    .child(self.commit_label.clone()),
            )
            .child(app_icon(IconName::ChevronDown, 12.0, theme.text_tertiary));

        let menu = self.menu.clone();
        let panel = {
            let search = self.search.clone();
            let commits = self.commits.clone();
            let selected = self.commit.clone();
            let on_pick = self.on_pick_commit.clone();
            let loading = self.loading;
            let has_more = self.has_more;
            let on_load_more = self.on_load_more.clone();
            move |handle: &ContextMenuHandle, _window: &mut Window, cx: &mut App| {
                let query = search.read(cx).content().to_owned();
                picker_panel(
                    handle,
                    &search,
                    &commits,
                    selected.as_deref(),
                    &query,
                    loading,
                    has_more,
                    &on_pick,
                    &on_load_more,
                    Theme::current(cx),
                )
            }
        };
        crate::primitives::popover(trigger, &menu, MenuAlign::BelowLeft, panel)
    }
}

/// The open commit list: a search field, then the filtered history.
///
/// The working tree sits first and is hidden while a query is active: it is a
/// source, not a commit, so filtering it away would be confusing.
///
/// Paging follows the scroll position rather than a "Load more" button: when
/// the last page's rows are on screen the list asks for the next one, and the
/// new rows land below the ones already read. The probe reads the shared scroll
/// handle, so a rebuild mid-page cannot re-ask.
#[allow(clippy::too_many_arguments)]
fn picker_panel(
    handle: &ContextMenuHandle,
    search: &Entity<ComposerInput>,
    commits: &Rc<[GitCommit]>,
    selected_sha: Option<&str>,
    query: &str,
    loading: bool,
    has_more: bool,
    on_pick: &ReviewPickCommitHandler,
    on_load_more: &ReviewLoadMoreHandler,
    theme: Theme,
) -> AnyElement {
    let q = query.trim().to_lowercase();
    let mut entries: Vec<(Option<String>, String, String, bool)> = Vec::new();
    if q.is_empty() {
        entries.push((
            None,
            "Working tree".to_string(),
            "Uncommitted changes".to_string(),
            selected_sha.is_none(),
        ));
    }
    for commit in commits.iter() {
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
            selected_sha == Some(commit.sha.as_str()),
        ));
    }

    let empty = entries.is_empty();
    let searching = !q.is_empty();
    let on_pick = on_pick.clone();
    let close = handle.clone();

    div()
        .id("commit-picker-panel")
        .w(px(PICKER_PANEL_WIDTH))
        .rounded(px(9.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .shadow_lg()
        .p(px(6.0))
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
                .child(div().flex_1().min_w_0().child(search.clone())),
        )
        .child(
            div()
                .id("commit-picker-list")
                .h(px(PICKER_LIST_MAX_HEIGHT))
                .overflow_y_scroll()
                .track_scroll(&handle.scroll_handle())
                .flex()
                .flex_col()
                .gap_y(px(2.0))
                .children(entries.into_iter().enumerate().map(
                    |(ix, (sha, subject, subtitle, selected))| {
                        let mut row = div()
                            .id(gpui::ElementId::Name(format!("commit-opt-{ix}").into()))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.overlay))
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
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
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
                        let on_pick = on_pick.clone();
                        let close = close.clone();
                        row.on_click(move |_, window, cx| {
                            on_pick(sha.clone(), window, cx);
                            close.close(window, cx);
                        })
                        .into_any_element()
                    },
                ))
                .when(loading, |el| {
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
                .when(!loading && empty, |el| {
                    el.child(
                        div()
                            .flex()
                            .justify_center()
                            .py(px(16.0))
                            .text_size(px(11.0))
                            .text_color(theme.text_tertiary)
                            .child(if searching {
                                "No commits match"
                            } else {
                                "No commits yet"
                            }),
                    )
                })
                .child(paging_probe(
                    handle,
                    has_more,
                    searching,
                    on_load_more.clone(),
                )),
        )
        .into_any_element()
}

/// Ask for the next page once the end of the loaded history is on screen.
///
/// This paints nothing: it is a zero-size child whose paint step reads the
/// list's shared scroll handle, which is the only place the live offset is
/// known. The handle also holds the armed flag, so a rebuild mid-page cannot
/// ask twice — it re-arms only when the scroll has moved away from the end.
fn paging_probe(
    handle: &ContextMenuHandle,
    has_more: bool,
    searching: bool,
    on_load_more: ReviewLoadMoreHandler,
) -> AnyElement {
    if !has_more {
        return div().into_any_element();
    }
    let scroll = handle.scroll_handle();
    let handle = handle.clone();
    canvas(
        move |bounds, _window, cx| {
            let max = scroll.max_offset().y;
            let near_end = max - scroll.offset().y <= px(PICKER_PAGE_THRESHOLD);
            if !near_end {
                handle.set_page_armed(true);
                return bounds;
            }
            if !handle.take_page_armed() {
                return bounds;
            }
            let on_load_more = on_load_more.clone();
            cx.spawn(async move |cx| {
                // Deferred a frame: this runs while painting, and the page
                // changes the list being painted.
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                cx.update(|cx| on_load_more(searching, cx));
            })
            .detach();
            bounds
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size(px(0.0))
    .into_any_element()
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
                            // The name truncates and the folder gives up its
                            // space first: an absolute path is mostly directory,
                            // so the file you are looking at has to survive.
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(6.0))
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text)
                                        .child(file_name.to_string()),
                                )
                                .when(!short_dir.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .min_w_0()
                                            .truncate()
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
