//! "View all" changes review tab: the commit picker, and one row per changed
//! file expanded into a diff viewer.

use std::{collections::HashSet, rc::Rc};

use console_core::{ChangesRow, GitCommit};
use zgx::{compose::prelude::*, reactive::Signal, scene::Color, theme::token};

use super::code_viewer::CodeViewerLine;
use super::diff_viewer::{DiffViewer, build_editor_diff_sized};
use super::{
    DIFF_ADDED, DIFF_REMOVED, base_name, canvas, console_color, short_parent_dir, text_color_token,
    token_accent_color, token_secondary_color, token_tertiary_color,
};
use crate::icons::{IconName, app_icon};

/// Code size and row height of a file diff in this view.
const REVIEW_FONT_SIZE: f32 = 11.0;
const REVIEW_LINE_HEIGHT: f32 = 18.0;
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
/// vertical padding.
const PICKER_ROW_HEIGHT: f32 = 46.0;

/// "View all" changes review tab: the commit picker, and one row per changed
/// file expanded into a diff viewer.
///
/// Git is the only source. Rows arrive as [`ChangesRow`] with the status
/// letter already normalised, so this file never sees the old session
/// spellings. The GPUI version's virtualized lists, comment targeting and
/// paged history listener depend on editor/list entities that have no compose
/// counterpart yet; the port renders the rows in a plain scrolling column and
/// exposes the same toggle/pick callbacks as closures.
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
    /// The picker's search query (the field renders inside the panel).
    search: Signal<String>,
    loading: bool,
    expanded: Rc<HashSet<String>>,
    on_toggle_collapsed: Rc<dyn Fn(String)>,
    on_pick_commit: Rc<dyn Fn(Option<String>)>,
}

impl ReviewTab {
    pub fn new(
        rows: Rc<[ChangesRow]>,
        commit: Option<String>,
        commit_label: String,
        commit_time: Option<String>,
        commits: Rc<[GitCommit]>,
        search: Signal<String>,
        loading: bool,
        expanded: Rc<HashSet<String>>,
        on_toggle_collapsed: impl Fn(String) + 'static,
        on_pick_commit: impl Fn(Option<String>) + 'static,
    ) -> Self {
        Self {
            rows,
            commit,
            commit_label,
            commit_time,
            commits,
            search,
            loading,
            expanded,
            on_toggle_collapsed: Rc::new(on_toggle_collapsed),
            on_pick_commit: Rc::new(on_pick_commit),
        }
    }

    pub fn view(&self) -> View {
        let rows = self.rows.clone();
        let total_additions: u32 = rows.iter().map(|c| c.additions).sum();
        let total_deletions: u32 = rows.iter().map(|c| c.deletions).sum();
        let file_count = rows.len();
        let is_worktree = self.commit.is_none();
        let commit_time = self.commit_time.clone();

        let header = column()
            .shrink_0()
            .px(12.)
            .py(8.)
            .gap_y(6.)
            .border_1()
            .border_color(token("console.sidebar"))
            .child(self.picker_chip())
            .child(
                row()
                    .items_center()
                    .gap(8.)
                    .child(
                        text(format!(
                            "{file_count} file{}",
                            if file_count == 1 { "" } else { "s" }
                        ))
                        .text_size(12.)
                        .text_color(token("console.text_secondary")),
                    )
                    .when(total_additions > 0, |row| {
                        row.child(
                            text(format!("+{total_additions}"))
                                .text_size(12.)
                                .font_family(FontFamily::Monospace)
                                .text_color(DIFF_ADDED),
                        )
                    })
                    .when(total_deletions > 0, |row| {
                        row.child(
                            text(format!("-{total_deletions}"))
                                .text_size(12.)
                                .font_family(FontFamily::Monospace)
                                .text_color(DIFF_REMOVED),
                        )
                    })
                    // When it was committed, pushed to the far right: the
                    // counts are what you scan, so they keep the near side.
                    .children(commit_time.map(|when| {
                        div().grow().min_w(0.).child(
                            text(when)
                                .min_w(0.)
                                .truncate()
                                .text_size(11.)
                                .text_color(token("console.text_tertiary")),
                        )
                    })),
            );

        let expanded = self.expanded.clone();
        let on_toggle_collapsed = self.on_toggle_collapsed.clone();
        component(move |cx| {
            let scroll_offset = cx.state(0.0_f32);
            let body = if rows.is_empty() {
                scroll(scroll_offset)
                    .id("changes-review-scroll")
                    .grow()
                    .min_h(0.)
                    .child(
                        row()
                            .items_center()
                            .justify_center()
                            .py(48.)
                            .text_size(12.)
                            .text_color(token("console.text_tertiary"))
                            .child(if is_worktree {
                                "No uncommitted changes"
                            } else {
                                "Nothing changed in this commit"
                            }),
                    )
            } else {
                scroll(scroll_offset)
                    .id("changes-review-scroll")
                    .grow()
                    .min_h(0.)
                    .child(
                        column().children(
                            rows.iter()
                                .enumerate()
                                .map(|(ix, entry)| {
                                    let is_collapsed = !expanded.contains(&entry.path);
                                    render_review_entry(
                                        ix,
                                        entry,
                                        is_collapsed,
                                        &expanded,
                                        &on_toggle_collapsed,
                                    )
                                })
                                .collect::<Vec<_>>(),
                        ),
                    )
            };

            column()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .bg(canvas())
                .child(header)
                .child(body)
        })
    }

    /// The chip naming what is being compared, which opens the picker.
    fn picker_chip(&self) -> View {
        let icon = if self.commit.is_none() {
            IconName::FileDiff
        } else {
            IconName::GitCommitHorizontal
        };
        let commit_label = self.commit_label.clone();
        let panel = self.commit_picker_panel();

        component(move |cx| {
            let open = cx.state(false);
            let open_read = open.clone();
            let chip = row()
                .id("commit-picker-chip")
                .items_center()
                .gap(8.)
                .w_full()
                .rounded(8.)
                .border_1()
                .border_color(token("console.border"))
                .bg(token("console.surface"))
                .px(10.)
                .py(7.)
                .cursor(zgx::cursor::Cursor::Pointer)
                .hover(|style| style.border_color(token("console.overlay_strong")))
                .on_click(move || {
                    open.set(!open.get());
                })
                .child(app_icon(icon, 14.))
                .child(
                    text(commit_label)
                        .grow()
                        .min_w(0.)
                        .overflow_hidden()
                        .truncate()
                        .text_size(12.)
                        .text_color(text_color_token()),
                )
                .child(app_icon(IconName::ChevronDown, 12.));
            if open_read.get() {
                column().w_full().child(chip).child(panel).into()
            } else {
                column().w_full().child(chip).into()
            }
        })
    }

    /// The commit picker panel. The GPUI version virtualized the list, paged
    /// history through a scroll listener and filtered with a live search; the
    /// compose port renders the loaded commits in a bounded scrolling list.
    fn commit_picker_panel(&self) -> View {
        let commits = self.commits.clone();
        let selected = self.commit.clone();
        let loading = self.loading;
        let search = self.search.clone();
        let on_pick = self.on_pick_commit.clone();

        let searching = !search.get().trim().is_empty();
        let mut entries: Vec<(Option<String>, String, String, bool)> =
            Vec::with_capacity(commits.len() + usize::from(!searching));
        if !searching {
            entries.push((
                None,
                "Working tree".to_owned(),
                "Uncommitted changes".to_owned(),
                selected.is_none(),
            ));
        }
        for commit in commits.iter() {
            let subject = commit.subject.clone();
            if searching
                && !subject
                    .to_lowercase()
                    .contains(&search.get().to_lowercase())
            {
                continue;
            }
            entries.push((
                Some(commit.sha.clone()),
                subject,
                format!("{} · {}", commit.short_sha, commit.author),
                selected.as_deref() == Some(commit.sha.as_str()),
            ));
        }

        let empty = entries.is_empty();
        let rows = Rc::new(entries);
        let list_rows = rows.clone();
        let list_pick = on_pick.clone();

        component(move |cx| {
            let list_offset = cx.state(0.0_f32);
            column()
                .id("commit-picker-panel")
                .w(PICKER_PANEL_WIDTH)
                .min_w(0.)
                .overflow_hidden()
                .rounded(9.)
                .border_1()
                .border_color(token("console.border"))
                .bg(token("console.surface"))
                .p(6.)
                .gap_y(4.)
                .child(
                    row()
                        .shrink_0()
                        .h(30.)
                        .px(8.)
                        .rounded(7.)
                        .border_1()
                        .border_color(token("console.overlay_strong"))
                        .items_center()
                        .gap(6.)
                        .child(app_icon(IconName::Search, 13.))
                        .child(text_input("Search commits", search.clone())),
                )
                .child(
                    column()
                        .id("commit-picker-list")
                        .h(PICKER_LIST_MAX_HEIGHT)
                        .w_full()
                        .min_w(0.)
                        .overflow_hidden()
                        .when(loading, |list| {
                            list.child(
                                row()
                                    .justify_center()
                                    .py(16.)
                                    .text_size(11.)
                                    .text_color(token("console.text_tertiary"))
                                    .child("Loading commits…"),
                            )
                        })
                        .when(!loading && empty, |list| {
                            list.child(
                                row()
                                    .justify_center()
                                    .py(16.)
                                    .text_size(11.)
                                    .text_color(token("console.text_tertiary"))
                                    .child(if searching {
                                        "No commits match"
                                    } else {
                                        "No commits yet"
                                    }),
                            )
                        })
                        .when(!empty, |list| {
                            list.child(
                                scroll(list_offset).w_full().h_full().scrollbar(true).child(
                                    column().children(
                                        (0..rows.len()).map(|ix| {
                                            commit_option_row(ix, &list_rows, &list_pick)
                                        }),
                                    ),
                                ),
                            )
                        }),
                )
        })
    }
}

fn commit_option_row(
    ix: usize,
    entries: &[(Option<String>, String, String, bool)],
    on_pick: &Rc<dyn Fn(Option<String>)>,
) -> View {
    let Some((sha, subject, subtitle, selected)) = entries.get(ix) else {
        return div().h(PICKER_ROW_HEIGHT);
    };
    let sha = sha.clone();
    let on_pick = on_pick.clone();
    row()
        .id(format!("commit-opt-{ix}"))
        // Full width, not content width: a long subject must truncate, not
        // spill out of the panel.
        .w_full()
        .min_w(0.)
        .h(PICKER_ROW_HEIGHT)
        .shrink_0()
        .items_center()
        .gap(8.)
        .px(8.)
        .rounded(6.)
        .cursor(zgx::cursor::Cursor::Pointer)
        .when(*selected, |row| row.bg(token("console.overlay_strong")))
        .when(!*selected, |row| {
            row.hover(|style| style.bg(token("console.overlay")))
        })
        .on_click(move || on_pick(sha.clone()))
        .child(
            div()
                .w(12.)
                .shrink_0()
                .children((*selected).then(|| app_icon(IconName::Check, 11.))),
        )
        .child(
            column()
                .grow()
                .min_w(0.)
                .child(
                    text(subject.clone())
                        .min_w(0.)
                        .truncate()
                        .text_size(12.)
                        .text_color(text_color_token()),
                )
                .child(
                    text(subtitle.clone())
                        .min_w(0.)
                        .truncate()
                        .text_size(10.5)
                        .text_color(token("console.text_tertiary")),
                ),
        )
}

/// The status letter's badge: its label and colour, matching the shared badge
/// rules the file tree and the phone use.
fn status_badge(status: &str) -> (&'static str, Color) {
    match status {
        "A" => ("A", DIFF_ADDED),
        "M" => ("M", console_color(0xE0, 0xB3, 0x6A, 0xFF)),
        "D" => ("D", DIFF_REMOVED),
        "R" | "C" => ("R", token_accent_color()),
        "?" => ("?", token_tertiary_color()),
        "U" => ("U", DIFF_REMOVED),
        _ => ("?", token_secondary_color()),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_review_entry(
    _ix: usize,
    entry: &ChangesRow,
    is_collapsed: bool,
    _expanded: &HashSet<String>,
    on_toggle_collapsed: &Rc<dyn Fn(String)>,
) -> View {
    let file_name = base_name(&entry.path);
    let short_dir = short_parent_dir(&entry.path);
    let path_for_toggle = entry.path.clone();
    let (status_label, status_color) = status_badge(entry.status);
    let on_toggle = on_toggle_collapsed.clone();
    let additions = entry.additions;
    let deletions = entry.deletions;
    let untracked = entry.status == "?";
    let failed = entry.diff_failed;

    // One diff per expanded row, rebuilt when the row's diff text changes:
    // the caller keys the whole entry view on the row's update time.
    let diff_lines: Option<Rc<[CodeViewerLine]>> = if is_collapsed {
        None
    } else {
        entry
            .diff_text
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .map(|text| {
                Rc::from(
                    build_editor_diff_sized(
                        text,
                        &entry.path,
                        REVIEW_FONT_SIZE,
                        REVIEW_LINE_HEIGHT,
                    )
                    .lines
                    .to_vec(),
                )
            })
    };

    let header = row()
        .id(format!("review-header-{}", entry.path))
        .items_center()
        .justify_between()
        .gap(8.)
        .px(14.)
        .h(REVIEW_ROW_HEIGHT)
        .shrink_0()
        .cursor(zgx::cursor::Cursor::Pointer)
        .hover(|style| style.bg(token("console.overlay")))
        .on_click(move || on_toggle(path_for_toggle.clone()))
        .child(
            row()
                .items_center()
                .gap(8.)
                .min_w(0.)
                .grow()
                .child(app_icon(
                    if is_collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    },
                    11.,
                ))
                .child(app_icon(IconName::File, 14.))
                .child(
                    row()
                        .items_baseline()
                        .gap(6.)
                        .min_w(0.)
                        .grow()
                        .child(
                            text(file_name)
                                .min_w(0.)
                                .truncate()
                                .text_size(12.)
                                .font_weight(500)
                                .text_color(text_color_token()),
                        )
                        .when(!short_dir.is_empty(), |row| {
                            row.child(
                                text(short_dir)
                                    .min_w(0.)
                                    .truncate()
                                    .text_size(10.)
                                    .font_family(FontFamily::Monospace)
                                    .text_color(token("console.text_tertiary")),
                            )
                        }),
                ),
        )
        .child(
            row()
                .shrink_0()
                .items_center()
                .gap(8.)
                // Untracked files carry no line counts: `git diff HEAD`
                // reports nothing for a path HEAD has never seen, so the
                // server has no numbers to send. The width is reserved either
                // way so the status badge stays in the same column.
                .when(untracked, |row| {
                    row.child(div().min_w(COUNT_COLUMN_MIN_WIDTH))
                })
                .when(!untracked, |entry_row| {
                    entry_row.child(
                        row()
                            .min_w(COUNT_COLUMN_MIN_WIDTH)
                            .justify_end()
                            .gap(8.)
                            .child(
                                text(format!("+{additions}"))
                                    .text_size(11.)
                                    .font_family(FontFamily::Monospace)
                                    .text_color(DIFF_ADDED),
                            )
                            .child(
                                text(format!("-{deletions}"))
                                    .text_size(11.)
                                    .font_family(FontFamily::Monospace)
                                    .text_color(DIFF_REMOVED),
                            ),
                    )
                })
                .child(
                    row()
                        .items_center()
                        .justify_center()
                        .w(18.)
                        .h(18.)
                        .rounded(4.)
                        .border_1()
                        .border_color(status_color)
                        .text_size(10.)
                        .font_weight(700)
                        .text_color(status_color)
                        .child(status_label),
                ),
        );

    let mut entry_view = column().w_full().child(header);
    if !is_collapsed && diff_lines.is_none() {
        // Expanded with no patch to show. A failed fetch says so: it used to
        // read "Loading patch…" forever, waiting on something that was never
        // coming. Anything else is genuinely still in flight.
        let (label, color) = if failed {
            ("Could not load this patch", DIFF_REMOVED)
        } else {
            ("Loading patch…", token_tertiary_color())
        };
        entry_view = entry_view.child(
            div()
                .px(14.)
                .py(6.)
                .text_size(11.)
                .text_color(color)
                .child(label),
        );
    }
    if let Some(lines) = diff_lines {
        let height = lines.len() as f32 * REVIEW_LINE_HEIGHT + 8.0;
        entry_view = entry_view.child(
            div()
                .id(format!("review-diff-box-{}", entry.path))
                .w_full()
                .h(height)
                .overflow_hidden()
                .child(DiffViewer::new(lines).view()),
        );
    }
    entry_view
}
