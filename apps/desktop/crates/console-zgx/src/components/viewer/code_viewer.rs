//! High-performance virtualized code viewer with syntax highlighting and
//! text selection. Ported from the GPUI `code_viewer`.

use std::{ops::Range, path::Path, rc::Rc};

use console_core::{DiffLineKind, DiffResult};
use zgx::{compose::prelude::*, reactive::Signal, scene::Color, theme::token};

use super::{
    DIFF_ADDED, DIFF_ADDED_BG, DIFF_REMOVED, DIFF_REMOVED_BG, canvas, console_color,
    token_tertiary_color,
};

/// Single source of truth for code-row typography. All metrics that affect
/// both rendered geometry and hit-testing derive from this so the visible
/// glyph under a click stays correct when the size changes.
const CODE_TEXT_SIZE: f32 = 11.0;
/// Approximate width of one ASCII glyph at [`CODE_TEXT_SIZE`] in the
/// monospace font, for gutter sizing and content width.
pub const CHAR_WIDTH: f32 = CODE_TEXT_SIZE * 0.6;
/// Height of one code row, for row layout and hit-testing.
pub const CODE_LINE_HEIGHT: f32 = 18.0;

/// Key context a code viewer would sit under, so Cmd+C/Cmd+A bindings can be
/// scoped to it. The GPUI keybinding registration (`init_code_viewer_
/// keybindings`) has no compose counterpart yet; the context string is kept
/// so bindings can be scoped once they exist.
pub const CODE_VIEWER_CONTEXT: &str = "CodeViewer";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CodePosition {
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeSelection {
    pub anchor: CodePosition,
    pub head: CodePosition,
}

impl CodeSelection {
    pub fn new(anchor: CodePosition, head: CodePosition) -> Self {
        Self { anchor, head }
    }

    pub fn start(&self) -> CodePosition {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> CodePosition {
        self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    pub fn line_col_range(&self, line_idx: usize, line_len: usize) -> Option<(usize, usize)> {
        let start = self.start();
        let end = self.end();

        if line_idx < start.line || line_idx > end.line || self.is_empty() {
            return None;
        }

        let start_col = if line_idx == start.line {
            start.col.min(line_len)
        } else {
            0
        };

        let end_col = if line_idx == end.line {
            end.col.min(line_len)
        } else {
            line_len
        };

        (start_col <= end_col).then_some((start_col, end_col))
    }
}

/// Selection shared between the viewer and its host. In GPUI this lived in an
/// `Entity`; a signal is the compose equivalent.
#[derive(Clone, Default, PartialEq)]
pub struct SelectionState {
    pub selection: Option<CodeSelection>,
    pub is_dragging: bool,
}

/// One rendered code row: optional line numbers, an optional diff gutter
/// (`+`/`-`), row and text colours, and the token ranges. The GPUI original
/// carried `highlight::Token`s; the compose port carries pre-coloured spans.
#[derive(Clone, Debug)]
pub struct CodeViewerLine {
    pub line_no: Option<usize>,
    pub old_line_no: Option<usize>,
    pub new_line_no: Option<usize>,
    pub gutter: Option<&'static str>,
    pub gutter_color: Option<Color>,
    pub bg_color: Option<Color>,
    pub text_color: Option<Color>,
    pub text: String,
    pub tokens: Vec<(Range<usize>, Color)>,
}

const fn capture_color(red: u8, green: u8, blue: u8) -> Color {
    console_color(red, green, blue, 0xFF)
}

fn syntax_color(capture: syntax::Capture) -> Color {
    match capture {
        syntax::Capture::Keyword => capture_color(0xFF, 0x7B, 0x72),
        syntax::Capture::String => capture_color(0xA5, 0xD6, 0xFF),
        syntax::Capture::Comment => capture_color(0x8B, 0x94, 0x9E),
        syntax::Capture::Number => capture_color(0x79, 0xC0, 0xFF),
        syntax::Capture::Function => capture_color(0xD2, 0xA8, 0xFF),
        syntax::Capture::Type => capture_color(0xFF, 0xA6, 0x57),
        syntax::Capture::Plain => capture_color(0xE6, 0xED, 0xF3),
    }
}

/// Helper to tokenize a whole file once for a given file path, splitting the
/// spans per line exactly as the GPUI original did.
pub fn build_file_lines(path: &str, content: &str) -> Vec<CodeViewerLine> {
    if content.is_empty() {
        return Vec::new();
    }
    let language = syntax::LanguageRegistry::for_path(Path::new(path));
    let highlighted = language.map(|l| syntax::highlight_themed(content, Some(l), 0, None));

    let char_to_byte: Option<Vec<usize>> = if content.is_ascii() {
        None
    } else {
        let mut table: Vec<usize> = content.char_indices().map(|(b, _)| b).collect();
        table.push(content.len());
        Some(table)
    };

    let to_byte = |char_offset: usize| -> usize {
        if let Some(table) = &char_to_byte {
            table.get(char_offset).copied().unwrap_or(content.len())
        } else {
            char_offset.min(content.len())
        }
    };

    let mut line_tokens: Vec<Vec<(Range<usize>, Color)>> = Vec::new();
    let mut line_starts = Vec::new();
    let mut offset = 0;
    for line in content.lines() {
        line_starts.push((offset, offset + line.len()));
        line_tokens.push(Vec::new());
        offset += line.len() + 1; // +1 for '\n'
    }

    if let Some(highlighted) = highlighted {
        for span in highlighted.spans {
            let span_start = to_byte(span.start);
            let span_end = to_byte(span.end);
            if span_start >= span_end {
                continue;
            }
            for (line_idx, &(l_start, l_end)) in line_starts.iter().enumerate() {
                if span_start < l_end && span_end > l_start {
                    let token_start = span_start.max(l_start) - l_start;
                    let token_end = span_end.min(l_end) - l_start;
                    if token_start < token_end {
                        line_tokens[line_idx]
                            .push((token_start..token_end, syntax_color(span.capture)));
                    }
                }
            }
        }
    }

    content
        .lines()
        .enumerate()
        .map(|(idx, line)| CodeViewerLine {
            line_no: Some(idx + 1),
            old_line_no: None,
            new_line_no: None,
            gutter: None,
            gutter_color: None,
            bg_color: None,
            text_color: None,
            text: line.to_string(),
            tokens: std::mem::take(&mut line_tokens[idx]),
        })
        .collect()
}

/// Helper to tokenize diff lines once for a given file path.
pub fn build_diff_lines(path: &str, diff: &DiffResult) -> Vec<CodeViewerLine> {
    let language = syntax::LanguageRegistry::for_path(Path::new(path));

    diff.lines
        .iter()
        .map(|line| {
            let tokens = language
                .map(|l| {
                    syntax::highlight_themed(&line.text, Some(l), 0, None)
                        .spans
                        .into_iter()
                        .filter_map(|s| {
                            let start = s.start.min(line.text.len());
                            let end = s.end.min(line.text.len());
                            (start < end).then_some((start..end, syntax_color(s.capture)))
                        })
                        .collect()
                })
                .unwrap_or_default();

            let (gutter, gutter_color, bg_color) = match line.kind {
                DiffLineKind::Added => ("+", DIFF_ADDED, Some(DIFF_ADDED_BG)),
                DiffLineKind::Removed => ("-", DIFF_REMOVED, Some(DIFF_REMOVED_BG)),
                DiffLineKind::Context => (" ", token_tertiary_color(), None),
            };

            CodeViewerLine {
                line_no: None,
                old_line_no: line.old_no,
                new_line_no: line.new_no,
                gutter: Some(gutter),
                gutter_color: Some(gutter_color),
                bg_color,
                text_color: None,
                text: line.text.clone(),
                tokens,
            }
        })
        .collect()
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Floor a selection byte range to UTF-8 char boundaries. Selection columns
/// are display columns (`x / CHAR_WIDTH`), which land mid-char on any
/// multi-byte text. Returns `None` when nothing highlightable remains.
pub fn floor_selection_range(text: &str, range: (usize, usize)) -> Option<(usize, usize)> {
    let (start, end) = range;
    if start >= end || start >= text.len() {
        return None;
    }
    let start = floor_char_boundary(text, start);
    let end = floor_char_boundary(text, end);
    (start < end).then_some((start, end))
}

/// The text a selection covers, joining lines with newlines — the GPUI
/// clipboard handler's body, minus the clipboard write itself (compose hosts
/// own the clipboard).
pub fn selection_text(lines: &[CodeViewerLine], selection: CodeSelection) -> String {
    if selection.is_empty() {
        return String::new();
    }
    let start = selection.start();
    let end = selection.end();

    let mut result = String::new();
    let end_line = end.line.min(lines.len().saturating_sub(1));
    for (line_idx, line) in lines.iter().enumerate().take(end_line + 1).skip(start.line) {
        let line_text = &line.text;
        let line_len = line_text.len();

        let s_col = if line_idx == start.line {
            start.col.min(line_len)
        } else {
            0
        };

        let e_col = if line_idx == end.line {
            end.col.min(line_len)
        } else {
            line_len
        };

        if s_col <= e_col {
            let start = floor_char_boundary(line_text, s_col);
            let end = floor_char_boundary(line_text, e_col);
            if start < end {
                result.push_str(&line_text[start..end]);
            }
        }

        if line_idx < end.line {
            result.push('\n');
        }
    }
    result
}

/// A selection spanning every line, for select-all.
pub fn select_all(lines: &[CodeViewerLine]) -> Option<CodeSelection> {
    let last = lines.last()?;
    Some(CodeSelection::new(
        CodePosition { line: 0, col: 0 },
        CodePosition {
            line: lines.len().saturating_sub(1),
            col: last.text.len(),
        },
    ))
}

/// High-performance virtualized code viewer: fixed-height rows through
/// `virtual_list`, vertical plus horizontal scrolling, and per-row token
/// colours from the syntax highlighter.
///
/// The GPUI version tracked window mouse events for drag selection and copied
/// through bound actions; compose exposes neither mechanism the same way, so
/// a row click places the selection anchor and the host reads the selection
/// through [`CodeViewer::selection`] (or the [`selection_text`] helper).
pub struct CodeViewer {
    id: String,
    lines: Rc<[CodeViewerLine]>,
    selection: Option<Signal<SelectionState>>,
    empty_message: Option<String>,
}

impl CodeViewer {
    pub fn new(id: impl Into<String>, lines: Rc<[CodeViewerLine]>) -> Self {
        Self {
            id: id.into(),
            lines,
            selection: None,
            empty_message: None,
        }
    }

    /// Host-owned selection state, shared across rebuilds. Without it the
    /// viewer keeps its own.
    pub fn selection(mut self, selection: Signal<SelectionState>) -> Self {
        self.selection = Some(selection);
        self
    }

    pub fn empty_message(mut self, msg: impl Into<String>) -> Self {
        self.empty_message = Some(msg.into());
        self
    }

    pub fn selection_state(&self) -> Option<Signal<SelectionState>> {
        self.selection.clone()
    }

    pub fn view(&self) -> View {
        let lines = self.lines.clone();
        let empty_message = self.empty_message.clone();
        let host_selection = self.selection.clone();
        let id = self.id.clone();

        component(move |cx| {
            if lines.is_empty() {
                return column()
                    .id(format!("code-viewer-empty-{id}"))
                    .w_full()
                    .h_full()
                    .items_center()
                    .justify_center()
                    .bg(canvas())
                    .text_size(CODE_TEXT_SIZE)
                    .text_color(token("console.text_tertiary"))
                    .child(empty_message.unwrap_or_else(|| "Empty".to_owned()));
            }

            let v_offset = cx.state(0.0_f32);
            let h_offset = cx.state(0.0_f32);
            let selection = host_selection
                .clone()
                .unwrap_or_else(|| cx.state(SelectionState::default()));

            // Max line number for gutter sizing. Digit width is the same
            // monospace ratio as the code text, so the gutter measures
            // identically to the body it labels.
            let max_line = lines.len().max(1);
            let line_num_width = (format!("{max_line}").len() as f32 * CHAR_WIDTH + 18.0).max(28.0);
            let has_dual_line_numbers = lines
                .first()
                .is_some_and(|l| l.old_line_no.is_some() || l.new_line_no.is_some());
            let gutter_offset = if has_dual_line_numbers {
                28.0 + 28.0 + 12.0 + 12.0
            } else {
                line_num_width + 12.0
            };
            let max_cols = lines.iter().map(|l| l.text.len()).max().unwrap_or(80);
            let content_width = gutter_offset + (max_cols as f32 * CHAR_WIDTH) + 64.0;

            let gutter_lines = lines.clone();
            let row_lines = lines.clone();
            let row_selection = selection.clone();
            let list = virtual_list(
                v_offset.clone(),
                CODE_LINE_HEIGHT,
                8,
                {
                    let lines = lines.clone();
                    move || lines.len()
                },
                |index| index,
                move |_, index, _| {
                    code_row(
                        index,
                        &row_lines,
                        &gutter_lines,
                        has_dual_line_numbers,
                        line_num_width,
                        &row_selection,
                    )
                },
            )
            .w(content_width)
            .min_h(0.);

            column()
                .id(format!("code-viewer-root-{id}"))
                .relative()
                .w_full()
                .h_full()
                .min_h(0.)
                .min_w(0.)
                .bg(canvas())
                .child(
                    scroll(v_offset)
                        .id(format!("code-viewer-container-{id}"))
                        .w_full()
                        .h_full()
                        .grow()
                        .min_h(0.)
                        .scrollbar(true)
                        .child(scroll_x(h_offset).w_full().h_full().child(list)),
                )
        })
    }
}

fn code_row(
    index: usize,
    lines: &[CodeViewerLine],
    _gutter_lines: &[CodeViewerLine],
    has_dual_line_numbers: bool,
    line_num_width: f32,
    selection: &Signal<SelectionState>,
) -> View {
    let Some(line) = lines.get(index) else {
        return div().h(CODE_LINE_HEIGHT);
    };

    let bg = line.bg_color.unwrap_or(Color(0, 0, 0, 0));
    let default_text_color = line.text_color.unwrap_or_else(text_solid_color);

    let gutter_view = if has_dual_line_numbers {
        let old_str = line.old_line_no.map_or(String::new(), |n| n.to_string());
        let new_str = line.new_line_no.map_or(String::new(), |n| n.to_string());
        row()
            .shrink_0()
            .items_center()
            .child(
                text(old_str)
                    .w(28.)
                    .shrink_0()
                    .text_align(TextAlign::Right)
                    .pr(5.)
                    .font_family(FontFamily::Monospace)
                    .text_size(9.5)
                    .text_color(token("console.text_ghost")),
            )
            .child(
                text(new_str)
                    .w(28.)
                    .shrink_0()
                    .text_align(TextAlign::Right)
                    .pr(6.)
                    .font_family(FontFamily::Monospace)
                    .text_size(9.5)
                    .text_color(token("console.text_ghost")),
            )
            .children(line.gutter.map(|gutter| {
                text(gutter)
                    .w(12.)
                    .shrink_0()
                    .text_size(10.5)
                    .font_weight(700)
                    .text_color(line.gutter_color.unwrap_or(default_text_color))
            }))
    } else {
        let num_str = line.line_no.map_or(String::new(), |n| n.to_string());
        text(num_str)
            .w(line_num_width)
            .shrink_0()
            .text_align(TextAlign::Right)
            .pr(10.)
            .font_family(FontFamily::Monospace)
            .text_size(10.)
            .text_color(token("console.text_ghost"))
    };

    let selection_range = selection.with_untracked(|state| {
        state
            .selection
            .as_ref()
            .and_then(|sel| sel.line_col_range(index, line.text.len()))
    });

    let display = if line.text.is_empty() {
        " ".to_owned()
    } else {
        line.text.clone()
    };

    let mut row = row()
        .id(format!("code-row-{index}"))
        .items_center()
        .w_full()
        .h(CODE_LINE_HEIGHT)
        .px(6.)
        .bg(bg)
        .cursor(zgx::cursor::Cursor::Text);
    row = row.child(gutter_view).child(
        rich_text()
            .shrink_0()
            .text_wrap(false)
            .text_size(CODE_TEXT_SIZE)
            .line_height(CODE_LINE_HEIGHT)
            .font_family(FontFamily::Monospace)
            .children(code_spans(
                &display,
                &line.tokens,
                default_text_color,
                selection_range,
            )),
    );

    let selection = selection.clone();
    row.on_click(move || {
        let pos = CodePosition {
            line: index,
            col: 0,
        };
        selection.update(|state| {
            state.selection = Some(CodeSelection::new(pos, pos));
            state.is_dragging = true;
        });
    })
}

fn text_solid_color() -> Color {
    console_color(0xE2, 0xE2, 0xE2, 0xFF)
}

/// Colour one line into `TextSpan`s, splitting runs on token boundaries and
/// on the selection exactly as the GPUI `code_runs_for_tokens` did. Selection
/// ranges are floored to char boundaries first.
fn code_spans(
    text: &str,
    tokens: &[(Range<usize>, Color)],
    default_color: Color,
    selection_range: Option<(usize, usize)>,
) -> Vec<TextSpan> {
    if text.is_empty() {
        return Vec::new();
    }

    let mut pieces: Vec<(Range<usize>, Color)> = Vec::new();
    let push = |pieces: &mut Vec<(Range<usize>, Color)>, range: Range<usize>, color: Color| {
        if range.is_empty() {
            return;
        }
        match pieces.last_mut() {
            Some((last_range, last_color))
                if *last_color == color && last_range.end == range.start =>
            {
                last_range.end = range.end;
            }
            _ => pieces.push((range, color)),
        }
    };

    let mut cursor = 0;
    for (range, color) in tokens {
        let start = range.start.min(text.len());
        let end = range.end.min(text.len());
        if start > cursor {
            push(&mut pieces, cursor..start, default_color);
            cursor = start;
        }
        if end > cursor {
            push(&mut pieces, cursor..end, *color);
            cursor = end;
        }
    }
    if cursor < text.len() {
        push(&mut pieces, cursor..text.len(), default_color);
    }

    // Selection highlighting: split any piece the range straddles and paint
    // the inside with the selection background.
    let selection_bg = console_color(0x2F, 0x52, 0x7A, 0xFF);
    let mut highlighted: Vec<(Range<usize>, Color)> = Vec::new();
    if let Some((sel_start, sel_end)) = selection_range
        && let Some((sel_start, sel_end)) = floor_selection_range(text, (sel_start, sel_end))
    {
        for (range, color) in pieces {
            if range.end <= sel_start || range.start >= sel_end {
                highlighted.push((range, color));
            } else if range.start >= sel_start && range.end <= sel_end {
                highlighted.push((range, selection_bg));
            } else {
                let overlap_start = range.start.max(sel_start);
                let overlap_end = range.end.min(sel_end);
                if range.start < overlap_start {
                    highlighted.push((range.start..overlap_start, color));
                }
                highlighted.push((overlap_start..overlap_end, selection_bg));
                if overlap_end < range.end {
                    highlighted.push((overlap_end..range.end, color));
                }
            }
        }
    } else {
        highlighted = pieces;
    }

    highlighted
        .into_iter()
        .map(|(range, color)| {
            text_span(&text[range.clone()])
                .text_color(color)
                .font_family(FontFamily::Monospace)
        })
        .collect()
}
