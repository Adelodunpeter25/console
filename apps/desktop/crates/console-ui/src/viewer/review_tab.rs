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
    AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement, ListOffset, ListState,
    ParentElement, RenderOnce, StatefulInteractiveElement, Styled, Window, div, list,
    prelude::FluentBuilder, px,
};

use crate::primitives::menu::{ConfirmEntry, SelectNextEntry, SelectPreviousEntry};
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
/// Rendered frames a freshly built diff view needs before it has measured its
/// viewport and painted its rows.
const DIFF_SETTLE_FRAMES: u8 = 8;
/// Height of a collapsed file row.
const REVIEW_ROW_HEIGHT: f32 = 34.0;
/// Width reserved for a row's `+N -N`. Untracked rows leave it empty so the
/// status badge stays in one column whether or not the numbers are known.
const COUNT_COLUMN_MIN_WIDTH: f32 = 64.0;
/// How tall the open commit list is before it scrolls.
const PICKER_LIST_MAX_HEIGHT: f32 = 260.0;
/// Width of the commit panel, matched to the chip it hangs under.
const PICKER_PANEL_WIDTH: f32 = 340.0;
/// Height of one commit row: a 12px subject over a 10.5px subtitle, plus the
/// vertical padding. Fixed so the rows line up and the list measures once.
const PICKER_ROW_HEIGHT: f32 = 46.0;
/// How many rows from the end of the loaded history the list asks for the next
/// page. Must exceed the rows the viewport shows at once — the panel fits
/// about six 46px rows in its 260px height — or the check can never be true
/// even with the list scrolled fully to the bottom (the transcript's
/// equivalent uses a threshold of 5 for the same reason).
const PICKER_PAGE_ROWS: usize = 8;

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
/// Asking for the next page of history. Takes no window: paging only starts a
/// fetch, and none is available where the scroll position is read.
pub type ReviewLoadMoreHandler = Rc<dyn Fn(&mut App) + 'static>;

#[derive(IntoElement)]
pub struct ReviewTab {
    rows: Rc<[ChangesRow]>,
    /// The commit being compared, absent for the working tree.
    commit: Option<String>,
    /// What the chip shows: the commit subject, or "Working tree".
    commit_label: String,
    /// When the selected commit was made, for the header. Absent for the
    /// working tree, which has no single time.
    commit_time: Option<String>,
    commits: Rc<[GitCommit]>,
    /// The app-owned search field, so focus and text survive the per-frame
    /// rebuild the same way the model picker's does.
    search: Entity<ComposerInput>,
    /// The picker's open state, held by the app so it survives the per-frame
    /// rebuild of this view.
    menu: ContextMenuHandle,
    /// The picker's row list. Virtualised, and the only place that sees a
    /// scroll — so it is what drives paging (see [`ReviewTab::load_more`]).
    commit_list_state: ListState,
    loading: bool,
    /// Shown instead of the clean-tree line when the list could not be read.
    empty_message: Option<String>,
    expanded: std::collections::HashSet<String>,
    on_toggle_collapsed: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_comment_target: ReviewCommentTargetHandler,
    sync_comments: ReviewSyncCommentsHandler,
    on_pick_commit: ReviewPickCommitHandler,
    list_state: Option<ListState>,
}

impl ReviewTab {
    /// Install the paging listener on the picker's row list.
    ///
    /// The list reports its visible range every time it scrolls, which is the
    /// only reliable moment to ask for more: a check run from `render` sees the
    /// offset once, before the list has been laid out, and scrolling an inner
    /// list does not re-render the Changes tab around it. That is why the
    /// previous render-time check fetched page one and then never again.
    ///
    /// Installed once per checkout, right after the row list is created, so
    /// re-rendering the tab does not replace a handler mid-scroll. Whether
    /// there is more to fetch is the caller's question, asked when the handler
    /// fires: it is discovered later, so it cannot be captured here.
    pub fn load_more(&self, on_load_more: ReviewLoadMoreHandler) {
        self.commit_list_state
            .set_scroll_handler(move |event, _window, cx| {
                if event.count == 0 {
                    return;
                }
                // Ask before the true end so the next page arrives while the
                // reader is still moving, not after they stall at the bottom.
                if event.visible_range.end + PICKER_PAGE_ROWS >= event.count {
                    on_load_more(cx);
                }
            });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rows: Rc<[ChangesRow]>,
        commit: Option<String>,
        commit_label: String,
        commit_time: Option<String>,
        commits: Rc<[GitCommit]>,
        search: Entity<ComposerInput>,
        menu: ContextMenuHandle,
        loading: bool,
        expanded: std::collections::HashSet<String>,
        on_toggle_collapsed: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
        on_comment_target: ReviewCommentTargetHandler,
        sync_comments: ReviewSyncCommentsHandler,
        on_pick_commit: ReviewPickCommitHandler,
    ) -> Self {
        Self {
            rows,
            commit,
            commit_label,
            commit_time,
            commits,
            search,
            menu,
            loading,
            empty_message: None,
            expanded,
            on_toggle_collapsed,
            on_comment_target,
            sync_comments,
            on_pick_commit,
            list_state: None,
            commit_list_state: ListState::new(0, gpui::ListAlignment::Top, px(0.0)),
        }
    }

    pub fn empty_message(mut self, message: Option<String>) -> Self {
        self.empty_message = message;
        self
    }

    pub fn list_state(mut self, list_state: ListState) -> Self {
        self.list_state = Some(list_state);
        self
    }

    pub fn commit_list_state(mut self, state: ListState) -> Self {
        self.commit_list_state = state;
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
                            })
                            // When it was committed, pushed to the far right:
                            // the counts are what you scan, so they keep the
                            // near side and stay where they are between commits.
                            .when_some(self.commit_time.clone(), |el, when| {
                                el.child(
                                    div().flex_1().min_w_0().flex().justify_end().child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(11.0))
                                            .text_color(theme.text_tertiary)
                                            .child(when),
                                    ),
                                )
                            }),
                    ),
            )
            .child(if rows.is_empty() {
                let empty_text = self.empty_message.clone().unwrap_or_else(|| {
                    if is_worktree {
                        "No uncommitted changes".to_string()
                    } else {
                        "Nothing changed in this commit".to_string()
                    }
                });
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
                            .child(empty_text),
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
                                Some(&on_comment_target),
                                Some(&sync_comments),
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
                                    Some(&on_comment_target),
                                    Some(&sync_comments),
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
            let commit_list_state = self.commit_list_state.clone();
            move |handle: &ContextMenuHandle, _window: &mut Window, cx: &mut App| {
                // The typed text, not the applied query: it decides whether the
                // working tree row shows and which empty state to draw.
                let query = search.read(cx).content().to_owned();
                picker_panel(
                    handle,
                    &search,
                    &commits,
                    selected.as_deref(),
                    &query,
                    loading,
                    &on_pick,
                    &commit_list_state,
                    Theme::current(cx),
                )
            }
        };
        crate::primitives::popover(trigger, &menu, MenuAlign::BelowLeft, panel)
    }
}

/// The open commit list: a search field, then the loaded history.
///
/// The working tree sits first and is hidden while a query is active: it is a
/// source, not a commit, so filtering it away would be confusing.
///
/// The rows are a virtualised [list], not a column of divs: a long history costs
/// nothing to keep around. Paging is not driven from here — see
/// [`ReviewTab::load_more`] — because a render-time check cannot see a scroll.
#[allow(clippy::too_many_arguments)]
fn picker_panel(
    handle: &ContextMenuHandle,
    search: &Entity<ComposerInput>,
    commits: &Rc<[GitCommit]>,
    selected_sha: Option<&str>,
    query: &str,
    loading: bool,
    on_pick: &ReviewPickCommitHandler,
    list_state: &ListState,
    theme: Theme,
) -> AnyElement {
    // No filtering here. The rows arrive already matched by the server, which
    // is the only place that can see the whole history — matching locally would
    // only ever say "not in the pages loaded so far", and would disagree with
    // the server about what a query means.
    let searching = !query.trim().is_empty();
    // Capacity is known up front, so appending never reallocates. The subtitle
    // is built here rather than in the row: it is the same string for every
    // frame a row stays on screen.
    let mut entries: Vec<(Option<String>, String, String, bool, Option<String>)> =
        Vec::with_capacity(commits.len() + usize::from(!searching));
    if !searching {
        entries.push((
            None,
            "Working tree".to_string(),
            "Uncommitted changes".to_string(),
            selected_sha.is_none(),
            None,
        ));
    }
    for commit in commits.iter() {
        entries.push((
            Some(commit.sha.clone()),
            commit.subject.clone(),
            format!("{} · {}", commit.short_sha, commit.author),
            selected_sha == Some(commit.sha.as_str()),
            // Relative here, exact time on hover via the chip: a picker row is
            // for choosing, so "3h ago" orders the candidates while the exact
            // stamp would crowd out the subject.
            Some(crate::utils::format_commit_time_ago(&commit.date)),
        ));
    }

    let empty = entries.is_empty();
    // The list needs its row count before it renders, and a page that lands
    // changes it. Resetting also drops the stale per-row measurements, which is
    // what makes the appended rows appear instead of the old height lingering —
    // and it drops the scroll position too, so re-anchor where the reader was,
    // or a page landing yanks the viewport back to the top and the new rows
    // look like nothing happened.
    if list_state.item_count() != entries.len() {
        let top = list_state.logical_scroll_top();
        list_state.reset(entries.len());
        if !entries.is_empty() {
            list_state.scroll_to(ListOffset {
                item_ix: top.item_ix.min(entries.len() - 1),
                offset_in_item: top.offset_in_item,
            });
        }
    }
    let entries = Rc::new(entries);

    // Keyboard navigation. The highlight lives on the menu handle (reset on
    // open/close); until the user arrows, it resolves to the selected row —
    // or the first row — so Enter always has a sensible target. The search
    // field holds focus, so these arrive as the menu actions bound on
    // `ConsoleMenu > ComposerInput`.
    let resolved = if entries.is_empty() {
        None
    } else {
        Some(match handle.highlighted() {
            Some(index) => index.min(entries.len() - 1),
            None => entries.iter().position(|entry| entry.3).unwrap_or(0),
        })
    };
    let on_pick = on_pick.clone();
    let close = handle.clone();

    div()
        .id("commit-picker-panel")
        .on_action({
            let handle = handle.clone();
            let list_state = list_state.clone();
            let count = entries.len();
            let resolved = resolved;
            move |_: &SelectNextEntry, window, cx| {
                if count == 0 {
                    return;
                }
                let current = handle
                    .highlighted()
                    .map(|index| index.min(count - 1))
                    .or(resolved)
                    .unwrap_or(0);
                let next = (current + 1) % count;
                handle.set_highlighted(Some(next));
                list_state.scroll_to_reveal_item(next);
                window.refresh();
                cx.stop_propagation();
            }
        })
        .on_action({
            let handle = handle.clone();
            let list_state = list_state.clone();
            let count = entries.len();
            let resolved = resolved;
            move |_: &SelectPreviousEntry, window, cx| {
                if count == 0 {
                    return;
                }
                let current = handle
                    .highlighted()
                    .map(|index| index.min(count - 1))
                    .or(resolved)
                    .unwrap_or(0);
                let next = (current + count - 1) % count;
                handle.set_highlighted(Some(next));
                list_state.scroll_to_reveal_item(next);
                window.refresh();
                cx.stop_propagation();
            }
        })
        .on_action({
            let handle = handle.clone();
            let entries = entries.clone();
            let resolved = resolved;
            let on_pick = on_pick.clone();
            let close = close.clone();
            move |_: &ConfirmEntry, window, cx| {
                let index = handle
                    .highlighted()
                    .map(|index| index.min(entries.len().saturating_sub(1)))
                    .or(resolved);
                if let Some((sha, ..)) = index.and_then(|index| entries.get(index)) {
                    on_pick(sha.clone(), window, cx);
                    close.close(window, cx);
                    window.refresh();
                }
                cx.stop_propagation();
            }
        })
        // A fixed width with clipping: the panel is anchored under the chip, so
        // it must not be stretched by its rows. Overflow was what made a long
        // subject paint outside the rounded card.
        .w(px(PICKER_PANEL_WIDTH))
        .min_w_0()
        .overflow_hidden()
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
                .child(div().flex_1().min_w_0().child(search.clone()))
                // Clear the query, and with it the search: the rows fall back
                // to the unfiltered history. Only drawn when there is text to
                // clear, so the row does not carry a dead control.
                .when(searching, |el| {
                    let search = search.clone();
                    el.child(
                        div()
                            .id("commit-search-clear")
                            .flex_none()
                            .size(px(16.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.overlay))
                            .child(app_icon(IconName::X, 10.0, theme.text_tertiary))
                            .on_click(move |_, window, cx| {
                                let search = search.clone();
                                search.update(cx, |input, cx| input.clear(cx));
                                let focus = search.read(cx).focus_handle.clone();
                                window.focus(&focus, cx);
                            }),
                    )
                }),
        )
        .child(
            div()
                .id("commit-picker-list")
                .h(px(PICKER_LIST_MAX_HEIGHT))
                // Bounded in both axes: the list must fit the panel, not be
                // widened by the widest row it holds.
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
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
                .when(!empty, |el| {
                    el.child(
                        list(list_state.clone(), move |ix, _window, _cx| {
                            let Some((sha, subject, subtitle, selected, when)) = entries.get(ix)
                            else {
                                return div().into_any_element();
                            };
                            let row = div()
                                .id(gpui::ElementId::Name(format!("commit-opt-{ix}").into()))
                                // Full width, not content width: a list sizes
                                // its rows to their content by default, so a
                                // long subject made the row wider than the panel
                                // and it spilled out instead of truncating.
                                .w_full()
                                .min_w_0()
                                .h(px(PICKER_ROW_HEIGHT))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .when(*selected || resolved == Some(ix), |el| {
                                    el.bg(theme.overlay_strong)
                                })
                                .when(!*selected && resolved != Some(ix), |el| {
                                    el.hover(|s| s.bg(theme.overlay))
                                })
                                .child(div().w(px(12.0)).flex_none().when(*selected, |el| {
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
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(12.0))
                                                .text_color(theme.text)
                                                .child(subject.clone()),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(10.5))
                                                .text_color(theme.text_tertiary)
                                                .child(subtitle.clone()),
                                        ),
                                )
                                // How long ago, hard against the right edge and
                                // never shrinking: it is the one column that
                                // lines up down the whole list.
                                .when_some(when.clone(), |el, when| {
                                    el.child(
                                        div()
                                            .flex_none()
                                            .whitespace_nowrap()
                                            .text_size(px(10.5))
                                            .text_color(theme.text_ghost)
                                            .child(when),
                                    )
                                });
                            let on_pick = on_pick.clone();
                            let close = close.clone();
                            let sha = sha.clone();
                            row.on_click(move |_, window, cx| {
                                on_pick(sha.clone(), window, cx);
                                close.close(window, cx);
                            })
                            .into_any_element()
                        })
                        .size_full(),
                    )
                }),
        )
        .into_any_element()
}

/// One changed file of a review: its header row and, when expanded, its diff.
///
/// Shared by the Changes tab and the pull request Code tab. Comments are
/// optional: with no handlers the diff has no comment gutter, which is what a
/// view that cannot take inline comments wants.
#[allow(clippy::too_many_arguments)]
pub fn render_review_entry(
    _ix: usize,
    entry: &ChangesRow,
    is_collapsed: bool,
    _list_state: Option<&ListState>,
    on_toggle_collapsed: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_comment_target: Option<&ReviewCommentTargetHandler>,
    sync_comments: Option<&ReviewSyncCommentsHandler>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    let theme = Theme::current(cx);
    let file_name = base_name(&entry.path);
    let short_dir = short_parent_dir(&entry.path);
    let path_for_toggle = entry.path.clone();
    let on_toggle_collapsed = on_toggle_collapsed.clone();
    // The letter and its weight come from the shared badge rules, the same table
    // the file tree and the phone use. Matching on status locally is what let
    // this row disagree with them about what a status reads as.
    let badge = console_shared::git_badges::GitBadge::from_code(entry.status);
    let status_label = badge.map(|b| b.label()).unwrap_or("?");
    let status_color = match badge.map(|b| b.role()) {
        Some(console_shared::git_badges::GitBadgeRole::Success) => theme.success,
        Some(console_shared::git_badges::GitBadgeRole::Warning) => theme.warning,
        Some(console_shared::git_badges::GitBadgeRole::Danger) => theme.danger,
        _ => theme.text_secondary,
    };
    let additions = entry.additions;
    let deletions = entry.deletions;
    // Untracked files now arrive with real counts (the server diffs them against
    // an empty tree), so the numbers show for them like any other row. Only a
    // rename, which git reports without churn, has nothing to say.
    let no_counts = entry.status == "R" && additions == 0 && deletions == 0;
    let failed = entry.diff_failed;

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
                let comment_handler = on_comment_target.cloned();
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
                            if let Some(comment_handler) = comment_handler {
                                view.on_comment_target(move |target| {
                                    comment_handler(comment_path.clone(), target);
                                });
                            }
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
                        // Untracked files carry no line counts: `git diff HEAD`
                        // reports nothing for a path HEAD has never seen, so the
                        // server has no numbers to send. Drawing the zeroes it
                        // fills in with would state as fact something nobody
                        // measured — they were really "unknown".
                        //
                        // The width is reserved either way so the status badge
                        // stays in the same column down the list. `min_w`, not
                        // `w`: a five-digit count widens its own row rather than
                        // being clipped.
                        .when(no_counts, |el| {
                            el.child(div().min_w(px(COUNT_COLUMN_MIN_WIDTH)))
                        })
                        .when(!no_counts, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .min_w(px(COUNT_COLUMN_MIN_WIDTH))
                                    .justify_end()
                                    .gap(px(8.0))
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
                                    ),
                            )
                        })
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
            // Expanded with no patch to show. A failed fetch says so: it used to
            // read "Loading patch…" forever, waiting on something that was never
            // coming. Anything else is genuinely still in flight.
            if failed {
                return el.child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .text_size(px(11.0))
                        .text_color(theme.danger)
                        .child("Could not load this patch"),
                );
            }
            // A reason there is nothing to draw (a patch too large to send)
            // reads as that reason; otherwise the patch is on its way.
            match entry.diff_note.clone() {
                Some(note) => el.child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .text_size(px(11.0))
                        .text_color(theme.text_tertiary)
                        .child(note),
                ),
                None => el.child(patch_skeleton(theme)),
            }
        })
        .when_some(editor_diff, |el, diff| {
            let overlay_rows = match sync_comments {
                Some(sync) => sync(
                    entry.path.clone(),
                    &diff.view,
                    &diff.commentable_lines,
                    window,
                    cx,
                ),
                None => 0,
            };
            let height =
                (diff.line_count + overlay_rows as usize) as f32 * REVIEW_LINE_HEIGHT + 8.0;
            // The diff view measures its viewport on its first frames and paints
            // nothing until it has, so a freshly mounted one is a black box. Keep
            // the skeleton over it for a few rendered frames (not a wall-clock
            // guess: a slow frame stretches the wait with it).
            let settle = window.use_keyed_state(
                gpui::ElementId::Name(
                    format!(
                        "review-settle-{}-{}-{}-{}",
                        entry.path, entry.status, entry.additions, entry.deletions
                    )
                    .into(),
                ),
                cx,
                |_, _| 0u8,
            );
            let frames = *settle.read(cx);
            let settling = frames < DIFF_SETTLE_FRAMES;
            if settling {
                window.on_next_frame(move |window, cx| {
                    settle.update(cx, |n, cx| {
                        *n += 1;
                        cx.notify();
                    });
                    window.refresh();
                });
            }
            el.child(
                div()
                    .id(gpui::ElementId::Name(
                        format!("review-diff-box-{}", entry.path).into(),
                    ))
                    .relative()
                    .w_full()
                    .h(px(height))
                    .overflow_hidden()
                    .child(DiffViewer::new(diff.view))
                    .when(settling, |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .overflow_hidden()
                                .child(patch_skeleton(theme)),
                        )
                    }),
            )
        })
        .into_any_element()
}

/// A pulsing stand-in for a patch on its way, in the diff's own black, so an
/// expanded file never shows a bare "loading" line or an empty box.
fn patch_skeleton(theme: Theme) -> AnyElement {
    crate::primitives::motion::pulse(std::time::Duration::from_millis(1400), move |phase| {
        let wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
        let color = theme.raised.opacity(0.45 + 0.35 * wave);
        let widths = [
            340.0, 520.0, 260.0, 610.0, 430.0, 180.0, 560.0, 300.0, 470.0, 240.0,
        ];
        div()
            .w_full()
            .bg(theme.chat_canvas)
            .px(px(14.0))
            .py(px(12.0))
            .flex()
            .flex_col()
            .gap(px(9.0))
            .children(
                widths
                    .iter()
                    .map(|w| div().w(px(*w)).h(px(10.0)).rounded(px(4.0)).bg(color)),
            )
            .into_any_element()
    })
    .into_any_element()
}
