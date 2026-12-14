//! The changed-file chip row under a turn's final assistant message: one chip
//! per file (icon, name, `+N -N`, hover diff popover), and a fold toggle
//! ("+N more" / "Show less") once the turn touched more files than fit.

use std::rc::Rc;

use console_core::types::{FileChangeSummary, SessionFileChange};
use gpui::{
    App, ElementId, IntoElement, ParentElement, Stateful, StatefulInteractiveElement, Styled, Task,
    Window, div, prelude::*, px,
};

use crate::primitives::{IconName, app_icon, base_name, file_type_icon, file_type_icon_for_key};
use crate::theme::Theme;

use super::diff_popover::with_diff_popover;

/// A turn's chip row shows this many chips while collapsed; beyond
/// `COLLAPSED_CHIPS + 1` files the rest fold into one "+N more" chip (a
/// "+1 more" chip would hide no more than the file it replaces).
const COLLAPSED_CHIPS: usize = 3;

/// Whole-session change totals for the pinned summary pill: one entry per
/// unique path, with churn summed across every turn that touched it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChangesSummary {
    pub files: usize,
    pub additions: u32,
    pub deletions: u32,
}

impl ChangesSummary {
    pub fn from_server(summary: &FileChangeSummary) -> Self {
        Self {
            files: summary.files as usize,
            additions: summary.additions,
            deletions: summary.deletions,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.files == 0
    }

    /// Nothing to draw in the pill: no files, or files whose churn cannot be
    /// counted.
    ///
    /// The pill is a ring split by added and removed lines with `+N -N` beside
    /// it. A binary file reports neither — git sends `-`/`-`, which arrives as
    /// zero — so the ring had no arcs to draw and both numbers were omitted,
    /// leaving an empty rounded rectangle that read as a broken control. An
    /// empty file, or one changed only by a rename or a mode change, lands in
    /// the same place. The file list still shows them; only the pill steps aside.
    pub fn is_drawable(&self) -> bool {
        !self.is_empty() && (self.additions > 0 || self.deletions > 0)
    }
}

/// One changed file of a turn, copied out of the server row once when the
/// session's changes arrive. Rows hold these behind an `Rc`, so rendering a
/// turn's chips each frame never copies a diff body.
pub struct TurnChange {
    pub path: String,
    pub parsed_diff: Option<console_core::ParsedDiff>,
    pub icon_key: Option<String>,
    pub turn_index: u32,
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
    pub diff_text: Option<String>,
}

impl TurnChange {
    pub fn from_change(change: &SessionFileChange) -> Self {
        Self {
            path: change.path.clone(),
            turn_index: change.turn_index,
            status: change.status.clone(),
            additions: change.additions,
            deletions: change.deletions,
            diff_text: change.diff_text.clone(),
            parsed_diff: change.parsed_diff.clone(),
            icon_key: change.icon_key.clone(),
        }
    }
}

/// Every changed file of one turn, in the order the agent touched them.
pub struct TurnChanges {
    /// The user message that started the turn; the fold state is keyed by it.
    pub user_message_id: String,
    pub files: Vec<TurnChange>,
}

/// Opens the diff of one changed file: `(path, turn_index, diff_text)`. The
/// diff text is `None` when the chip rows were loaded without diffs.
pub type OpenChangeHandler = Rc<
    dyn Fn(String, u32, Option<String>, Option<console_core::ParsedDiff>, &mut Window, &mut App) + 'static,
>;

/// Fetches one changed file's diff text: `(path, turn_index)`.
pub type LoadDiffHandler =
    Rc<dyn Fn(&str, u32, &mut App) -> Task<Option<(String, console_core::ParsedDiff)>> + 'static>;

/// Expands or collapses the chip row.
pub type ToggleChangesHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Build the chip row for one turn, or `None` when it changed no files.
pub fn turn_change_chips(
    key: &str,
    turn: &Rc<TurnChanges>,
    expanded: bool,
    on_open: Option<OpenChangeHandler>,
    on_toggle: Option<ToggleChangesHandler>,
    load_diff: Option<LoadDiffHandler>,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let count = turn.files.len();
    if count == 0 {
        return None;
    }
    let foldable = count > COLLAPSED_CHIPS + 1;
    let shown = if foldable && !expanded {
        COLLAPSED_CHIPS
    } else {
        count
    };
    let mut chips: Vec<Stateful<gpui::Div>> = (0..shown)
        .map(|index| {
            let chip_key = format!("{key}-{index}");
            let chip = file_change_chip(&chip_key, turn, index, theme, on_open.clone());
            with_diff_popover(
                chip,
                &chip_key,
                &turn.files[index],
                load_diff.clone(),
                theme,
                window,
                cx,
            )
        })
        .collect();
    if foldable {
        chips.push(more_changes_chip(
            key,
            count - COLLAPSED_CHIPS,
            expanded,
            theme,
            on_toggle,
        ));
    }
    Some(
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .pt(px(4.0))
            .children(chips),
    )
}

/// One changed-file chip: file-type icon, name, `+N -N`. A deleted file's
/// name is struck through. Clicking opens that file's diff for the turn.
fn file_change_chip(
    key: &str,
    turn: &Rc<TurnChanges>,
    index: usize,
    theme: &Theme,
    on_open: Option<OpenChangeHandler>,
) -> Stateful<gpui::Div> {
    let change = &turn.files[index];
    let name = base_name(&change.path).to_string();
    let deleted = change.status == "deleted";
    // The click handler holds the turn, not copies of the path and diff;
    // those are only cloned if the chip is actually clicked.
    let turn = turn.clone();
    div()
        .id(ElementId::Name(format!("turn-change-{key}").into()))
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(theme.border_strong)
        .cursor_pointer()
        .hover(|style| style.bg(theme.overlay))
        .child(match &change.icon_key {
            Some(k) if !k.is_empty() => file_type_icon_for_key(k, 14.0),
            _ => file_type_icon(&change.path, 14.0),
        })
        .child(
            div()
                .text_size(px(12.0))
                .text_color(if deleted {
                    theme.text_tertiary
                } else {
                    theme.text_secondary
                })
                .when(deleted, |element| element.line_through())
                .child(name),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(
                    div()
                        .text_color(theme.success)
                        .child(format!("+{}", change.additions)),
                )
                .child(
                    div()
                        .text_color(theme.danger)
                        .child(format!("-{}", change.deletions)),
                ),
        )
        .when_some(on_open, move |element, on_open| {
            element.on_click(move |_, window, cx| {
                cx.stop_propagation();
                let change = &turn.files[index];
                (on_open)(
                    change.path.clone(),
                    change.turn_index,
                    change.diff_text.clone(),
                    change.parsed_diff.clone(),
                    window,
                    cx,
                );
            })
        })
}

/// The fold toggle after a long chip row: "+N more" while collapsed, and the
/// same chip reading "Show less" once expanded. No hover popover.
fn more_changes_chip(
    key: &str,
    hidden: usize,
    expanded: bool,
    theme: &Theme,
    on_toggle: Option<ToggleChangesHandler>,
) -> Stateful<gpui::Div> {
    div()
        .id(ElementId::Name(format!("turn-change-more-{key}").into()))
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(theme.border_strong)
        .cursor_pointer()
        .hover(|style| style.bg(theme.overlay))
        .child(app_icon(
            if expanded {
                IconName::Minus
            } else {
                IconName::Plus
            },
            12.0,
            theme.text_tertiary,
        ))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text_secondary)
                .child(if expanded {
                    "Show less".to_string()
                } else {
                    format!("{hidden} more")
                }),
        )
        .when_some(on_toggle, |element, on_toggle| {
            element.on_click(move |_, window, cx| {
                cx.stop_propagation();
                (on_toggle)(window, cx);
            })
        })
}
