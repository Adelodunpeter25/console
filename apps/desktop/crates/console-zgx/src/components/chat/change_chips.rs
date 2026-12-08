//! Ported from GPUI `console-ui/src/chat/change_chips.rs`: the changed-file
//! chip row under a turn's final assistant message, with a fold toggle once
//! the turn touched more files than fit.

use std::rc::Rc;

use console_core::SessionFileChange;
use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::{
    BORDER, DANGER, OVERLAY, SUCCESS, TEXT_SECONDARY, TEXT_TERTIARY, base_name, file_type_icon,
};

/// A turn's chip row shows this many chips while collapsed; beyond
/// `COLLAPSED_CHIPS + 1` files the rest fold into one "+N more" chip.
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
    pub fn from_server(summary: &console_core::FileChangeSummary) -> Self {
        Self {
            files: summary.files as usize,
            additions: summary.additions,
            deletions: summary.deletions,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.files == 0
    }
}

/// One changed file of a turn, copied out of the server row once when the
/// session's changes arrive.
pub struct TurnChange {
    pub path: String,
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
        }
    }
}

/// Every changed file of one turn, in the order the agent touched them.
pub struct TurnChanges {
    /// The user message that started the turn; the fold state is keyed by it.
    pub user_message_id: String,
    pub files: Vec<TurnChange>,
}

/// Opens the diff of one changed file: `(path, turn_index, diff_text)`.
/// The diff text is `None` when the chip rows were loaded without diffs.
pub type OpenChangeHandler = Rc<dyn Fn(String, u32, Option<String>)>;
/// Expands or collapses the chip row.
pub type ToggleChangesHandler = Rc<dyn Fn()>;

/// Build the chip row for one turn, or `None` when it changed no files. The
/// GPUI version wraps each chip in a hover diff popover; compose has no
/// anchored popover yet, so the chips open the diff directly.
pub fn turn_change_chips(
    key: &str,
    turn: &Rc<TurnChanges>,
    expanded: bool,
    on_open: Option<OpenChangeHandler>,
    on_toggle: Option<ToggleChangesHandler>,
) -> Option<View> {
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
    let mut chips: Vec<View> = (0..shown)
        .map(|index| file_change_chip(&format!("{key}-{index}"), turn, index, on_open.clone()))
        .collect();
    if foldable {
        chips.push(more_changes_chip(
            key,
            count - COLLAPSED_CHIPS,
            expanded,
            on_toggle,
        ));
    }
    Some(row().w_full().flex_wrap().gap(6.).pt(4.).children(chips))
}

/// One changed-file chip: file-type icon, name, `+N -N`. A deleted file's
/// name is struck through. Clicking opens that file's diff for the turn.
fn file_change_chip(
    key: &str,
    turn: &Rc<TurnChanges>,
    index: usize,
    on_open: Option<OpenChangeHandler>,
) -> View {
    let change = &turn.files[index];
    let name = base_name(&change.path);
    let deleted = change.status == "deleted";
    let additions = change.additions;
    let deletions = change.deletions;
    // The handler holds the turn, not copies of the path and diff; those are
    // only cloned if the chip is actually clicked.
    let turn = Rc::clone(turn);
    let mut chip = row()
        .id(format!("turn-change-{key}"))
        .gap(6.)
        .px(8.)
        .py(3.)
        .rounded(7.)
        .border_1()
        .border_color(token(BORDER))
        .hover(|style| style.bg(token(OVERLAY)))
        .on_click(move || {
            if let Some(on_open) = &on_open {
                let change = &turn.files[index];
                let path = change.path.clone();
                let turn_index = change.turn_index;
                let diff_text = change.diff_text.clone();
                (on_open)(path, turn_index, diff_text);
            }
        })
        .child(file_type_icon(&change.path, 14.))
        .child(text(name).text_size(12.).text_color(token(if deleted {
            TEXT_TERTIARY
        } else {
            TEXT_SECONDARY
        })))
        .child(
            row()
                .gap(4.)
                .text_size(11.)
                .font_weight(600)
                .child(text(format!("+{additions}")).text_color(token(SUCCESS)))
                .child(text(format!("-{deletions}")).text_color(token(DANGER))),
        );
    if deleted {
        chip = chip.italic(true);
    }
    chip
}

/// The fold toggle after a long chip row: "+N more" while collapsed, and the
/// same chip reading "Show less" once expanded.
fn more_changes_chip(
    key: &str,
    hidden: usize,
    expanded: bool,
    on_toggle: Option<ToggleChangesHandler>,
) -> View {
    row()
        .id(format!("turn-change-more-{key}"))
        .gap(6.)
        .px(8.)
        .py(3.)
        .rounded(7.)
        .border_1()
        .border_color(token(BORDER))
        .hover(|style| style.bg(token(OVERLAY)))
        .on_click(move || {
            if let Some(on_toggle) = &on_toggle {
                on_toggle();
            }
        })
        .child(app_icon(
            if expanded {
                IconName::Minus
            } else {
                IconName::Plus
            },
            12.,
        ))
        .child(
            text(if expanded {
                "Show less".to_owned()
            } else {
                format!("{hidden} more")
            })
            .text_size(12.)
            .text_color(token(TEXT_SECONDARY)),
        )
}
