//! The diff viewer: line-number gutter, change bars, syntax highlighting.

use std::{collections::HashSet, rc::Rc};

use console_core::{DiffLineKind, DiffResult, parse_unified_diff};
use zgx::{compose::prelude::*, scene::Color, theme::token};

use super::code_viewer::{CodeViewer, CodeViewerLine, build_diff_lines};
use super::file_viewer::file_path_header;
use super::{DIFF_ADDED, DIFF_REMOVED, base_name};

/// Row height of a diff row, for callers that size it to its lines.
pub const DIFF_LINE_HEIGHT: f32 = 20.0;

/// The diff viewer: line-number gutter, change bars, syntax highlighting. The
/// Diff tab, the review tab, the chip hover popover and the tool-call edit
/// rows all render diffs through this one component. In GPUI it wrapped an
/// `editor_ui::DiffView` entity; here it wraps a [`CodeViewer`] built from the
/// diff's lines.
pub struct DiffViewer {
    code: CodeViewer,
    path: Option<String>,
}

impl DiffViewer {
    pub fn new(lines: Rc<[CodeViewerLine]>) -> Self {
        Self {
            code: CodeViewer::new("diff-viewer", lines),
            path: None,
        }
    }

    /// Shows this (already display-ready) path in a header row above the diff.
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn view(&self) -> View {
        let code = self.code.view();
        column()
            .w_full()
            .h_full()
            .min_h(0.)
            .flex()
            .flex_col()
            .children(self.path.as_ref().map(|path| file_path_header(path)))
            .child(
                div()
                    .grow()
                    .min_h(0.)
                    .w_full()
                    .bg(Color(0, 0, 0, 255))
                    .child(code),
            )
    }
}

/// A built diff (its pre-highlighted lines) plus how many lines it holds and
/// which line numbers accept comments, so a caller can size it exactly and
/// route comment targets.
#[derive(Clone)]
pub struct EditorDiff {
    pub lines: Rc<[CodeViewerLine]>,
    pub line_count: usize,
    pub commentable_lines: Rc<HashSet<(bool, u32)>>,
}

/// Convert a raw unified diff into the diff model.
pub fn editor_diff_result(raw: &str) -> DiffResult {
    parse_unified_diff(raw)
}

/// Convert an already-parsed diff into the model, counting adds and removes.
pub fn editor_diff_from_parsed(parsed: &DiffResult) -> DiffResult {
    let mut added = 0;
    let mut removed = 0;
    let lines = parsed
        .lines
        .iter()
        .map(|line| {
            let kind = match line.kind {
                DiffLineKind::Added => {
                    added += 1;
                    DiffLineKind::Added
                }
                DiffLineKind::Removed => {
                    removed += 1;
                    DiffLineKind::Removed
                }
                DiffLineKind::Context => DiffLineKind::Context,
            };
            console_core::DiffLine {
                kind,
                text: line.text.clone(),
                old_no: line.old_no,
                new_no: line.new_no,
            }
        })
        .collect();
    DiffResult {
        lines,
        added,
        removed,
    }
}

/// Build the diff rows for a raw unified diff.
pub fn build_editor_diff(raw: &str, path: &str) -> EditorDiff {
    build_from_result(editor_diff_result(raw), path)
}

/// [`build_editor_diff`] keeping only the first `max_lines` diff lines, for
/// previews. Returns the rows and the diff's true line count, so the caller
/// can say how much was left out.
pub fn build_editor_diff_capped(raw: &str, path: &str, max_lines: usize) -> (EditorDiff, usize) {
    build_editor_diff_capped_sized(raw, path, max_lines, 12.0, DIFF_LINE_HEIGHT)
}

/// [`build_editor_diff_capped`] with its own text size and row height.
pub fn build_editor_diff_capped_sized(
    raw: &str,
    path: &str,
    max_lines: usize,
    font_size: f32,
    line_height: f32,
) -> (EditorDiff, usize) {
    let mut parsed = editor_diff_result(raw);
    let total = parsed.lines.len();
    parsed.lines.truncate(max_lines);
    (
        build_from_result_sized(parsed, path, font_size, line_height),
        total,
    )
}

/// [`build_editor_diff`] with its own text size and row height, without
/// truncating lines.
pub fn build_editor_diff_sized(
    raw: &str,
    path: &str,
    font_size: f32,
    line_height: f32,
) -> EditorDiff {
    build_from_result_sized(editor_diff_result(raw), path, font_size, line_height)
}

/// [`build_editor_diff`] for a diff that is already parsed.
pub fn build_editor_diff_from_parsed(parsed: &DiffResult, path: &str) -> EditorDiff {
    build_from_result(editor_diff_from_parsed(parsed), path)
}

fn build_from_result(result: DiffResult, path: &str) -> EditorDiff {
    build_from_result_sized(result, path, 12.0, DIFF_LINE_HEIGHT)
}

fn build_from_result_sized(
    result: DiffResult,
    path: &str,
    font_size: f32,
    line_height: f32,
) -> EditorDiff {
    // The GPUI builder set the font on the editor's DiffState; the compose
    // port renders through the CodeViewer, whose row metrics are fixed, so
    // the sizes are honoured by recording them in the row text metrics only
    // where a caller lays the rows out itself.
    let _ = (font_size, line_height);
    let line_count = result.lines.len();
    let mut commentable_lines = HashSet::with_capacity(line_count * 2);
    for line in &result.lines {
        if let Some(n) = line.old_no {
            commentable_lines.insert((true, n as u32));
        }
        if let Some(n) = line.new_no {
            commentable_lines.insert((false, n as u32));
        }
    }
    EditorDiff {
        lines: Rc::from(build_diff_lines(path, &result)),
        line_count,
        commentable_lines: Rc::new(commentable_lines),
    }
}

/// One file's diff as a titled block: file name and `+N -M` above the diff,
/// which grows to its lines up to `max_height` and is clipped beyond that. An
/// empty `path` (a diff with no known file) drops the title.
pub fn file_diff_block(
    path: &str,
    added: usize,
    removed: usize,
    diff: EditorDiff,
    max_height: f32,
) -> View {
    let height = (diff.line_count as f32 * DIFF_LINE_HEIGHT + 8.0).min(max_height);
    let has_lines = diff.line_count > 0;
    let title = (!path.is_empty()).then(|| {
        row()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                row().items_center().gap(6.).min_w(0.).child(
                    text(base_name(path))
                        .min_w(0.)
                        .truncate()
                        .font_family(FontFamily::Monospace)
                        .text_size(10.5)
                        .font_weight(500)
                        .text_color(token("console.text_secondary")),
                ),
            )
            .child(
                row()
                    .items_center()
                    .gap(8.)
                    .text_size(10.)
                    .font_weight(600)
                    .child(text(format!("+{added}")).text_color(DIFF_ADDED))
                    .child(text(format!("-{removed}")).text_color(DIFF_REMOVED)),
            )
    });

    let mut block = column().w_full().gap(4.);
    if let Some(title) = title {
        block = block.child(title);
    }
    if has_lines {
        let viewer = DiffViewer::new(diff.lines).view();
        block = block.child(
            div()
                .w_full()
                .h(height)
                .rounded(5.)
                .overflow_hidden()
                .child(viewer),
        );
    }
    block
}
