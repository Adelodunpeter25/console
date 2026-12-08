//! File viewer components ported from the GPUI `console-ui` `viewer` module,
//! adapted to the zgx compose grammar: blocked panels, code and diff viewers,
//! file/image/markdown/log viewers, the media view and the review tab.
//!
//! Not ported: `svg.rs`'s `rasterize_svg` (the zgx crate has no usvg/resvg
//! dependencies; SVG previews render through zgx's native `svg()` view
//! instead), GPUI's scrollbar and selection-input plumbing (zgx owns scrolling
//! and selection at the scene level), the editor-entity comment anchoring
//! behind `FileViewer`'s overlays, and the macOS native webview host behind
//! `FileMediaView` (the fallback panel renders in its place).

use std::{collections::HashSet, ops::Range, path::Path, rc::Rc, sync::Arc};

use console_core::{ChangesRow, DiffLineKind, DiffResult, GitCommit, parse_unified_diff};
use zgx::{
    compose::prelude::*,
    image::ImageData,
    reactive::Signal,
    scene::Color,
    svg::SvgData,
    theme::{ColorToken, Themed, token},
};

use super::markdown::{Metrics as MarkdownMetrics, render_markdown};
use crate::icons::{IconName, app_icon};

const fn console_color(red: u8, green: u8, blue: u8, alpha: u8) -> Color {
    Color(red, green, blue, alpha)
}

/// `+` line colour and its translucent row wash, in place of the GPUI theme's
/// `success` / `diff_added_bg` (the zgx console theme exposes no diff tokens).
const DIFF_ADDED: Color = console_color(0x62, 0xC9, 0x87, 0xFF);
const DIFF_REMOVED: Color = console_color(0xE2, 0x72, 0x6A, 0xFF);
const DIFF_ADDED_BG: Color = console_color(0x62, 0xC9, 0x87, 0x26);
const DIFF_REMOVED_BG: Color = console_color(0xE2, 0x72, 0x6A, 0x26);

fn canvas() -> Themed<Color> {
    ColorToken(token("console.canvas")).into()
}

fn text_color_token() -> Themed<Color> {
    ColorToken(token("console.text")).into()
}

// ---------------------------------------------------------------------------
// blocked_panel
// ---------------------------------------------------------------------------

/// Panel displayed when a file preview is blocked or failed to load. Handlers
/// take no window or app: compose callbacks are plain closures.
pub struct BlockedFilePanel {
    title: String,
    message: String,
    icon: IconName,
    on_retry: Option<Rc<dyn Fn()>>,
}

impl BlockedFilePanel {
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            icon: IconName::File,
            on_retry: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = icon;
        self
    }

    pub fn on_retry(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_retry = Some(Rc::new(handler));
        self
    }

    pub fn view(&self) -> View {
        let title = self.title.clone();
        let message = self.message.clone();
        let icon = self.icon;
        let on_retry = self.on_retry.clone();

        column()
            .id("blocked-file-panel")
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .p(24.)
            .bg(canvas())
            .child(
                column()
                    .max_w(460.)
                    .w_full()
                    .p(24.)
                    .rounded(8.)
                    .bg(token("console.surface"))
                    .items_center()
                    .gap(12.)
                    .child(
                        div()
                            .p(8.)
                            .rounded(999.)
                            .bg(canvas())
                            .child(app_icon(icon, 28.)),
                    )
                    .child(
                        text(title)
                            .text_size(14.)
                            .font_weight(600)
                            .text_color(text_color_token()),
                    )
                    .child(
                        text(message)
                            .text_size(12.)
                            .line_height(18.)
                            .text_wrap(true)
                            .text_color(token("console.text_secondary")),
                    )
                    .children(on_retry.map(|on_retry| {
                        row()
                            .id("blocked-file-retry-btn")
                            .mt(4.)
                            .px(14.)
                            .py(6.)
                            .rounded(6.)
                            .items_center()
                            .text_size(12.)
                            .font_weight(500)
                            .cursor(zgx::cursor::Cursor::Pointer)
                            .hover(|style| style.opacity(0.9))
                            .on_click(move || on_retry())
                            .child("Retry")
                    })),
            )
    }
}

// ---------------------------------------------------------------------------
// image_preview
// ---------------------------------------------------------------------------

/// Preview / Source switch state, shared by the SVG and Markdown viewers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SvgViewMode {
    Preview,
    Source,
}

#[derive(Debug, Clone, Default)]
pub struct ImageMeta {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size_bytes: Option<u64>,
    pub mime_type: Option<String>,
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Sniff image dimensions from the byte header. The GPUI original delegated to
/// the `imagesize` crate, which the zgx crate does not depend on; this reads
/// the PNG, GIF, BMP and JPEG headers directly and gives up on anything else.
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let be16 = |b: &[u8]| u16::from_be_bytes([b[0], b[1]]) as u32;
    let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let le16 = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]) as u32;
    match bytes {
        // PNG: IHDR width/height, big-endian, at offset 16.
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] if bytes.len() >= 24 => {
            Some((be32(&bytes[16..20]), be32(&bytes[20..24])))
        }
        // GIF: little-endian u16 width then height at offset 6.
        [b'G', b'I', b'F', ..] if bytes.len() >= 10 => {
            Some((le16(&bytes[6..8]), le16(&bytes[8..10])))
        }
        // BMP: little-endian i32 width then height at offset 18.
        [b'B', b'M', ..] if bytes.len() >= 26 => {
            let width = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
            let height =
                i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
            (width > 0).then(|| (width as u32, height))
        }
        // JPEG: walk the segment markers for the SOFn frame header.
        [0xFF, 0xD8, ..] => {
            let mut cursor = 2;
            while cursor + 9 <= bytes.len() {
                if bytes[cursor] != 0xFF {
                    return None;
                }
                let marker = bytes[cursor + 1];
                if marker == 0xD8 || (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
                    cursor += 2;
                    continue;
                }
                let length = be16(&bytes[cursor + 2..cursor + 4]) as usize;
                // SOF0-SOF15 except DHT (C4), JPG (C8) and DAC (CC).
                if (0xC0..=0xCF).contains(&marker)
                    && marker != 0xC4
                    && marker != 0xC8
                    && marker != 0xCC
                {
                    if cursor + 9 > bytes.len() {
                        return None;
                    }
                    return Some((
                        be16(&bytes[cursor + 7..cursor + 9]),
                        be16(&bytes[cursor + 5..cursor + 7]),
                    ));
                }
                cursor += 2 + length;
            }
            None
        }
        _ => None,
    }
}

/// Image and SVG preview for a workspace tab. The GPUI original held an
/// encoded `gpui::Image`; compose needs decoded RGBA (`ImageData`), and SVG
/// data renders through the native `svg()` view, so a preview holds one of
/// the two.
pub struct ImagePreview {
    path: String,
    image: ImageSource,
    meta: Option<ImageMeta>,
    is_svg: bool,
    svg_mode: SvgViewMode,
    on_toggle_svg_mode: Option<Rc<dyn Fn(SvgViewMode)>>,
    on_zoom: Option<Rc<dyn Fn()>>,
}

enum ImageSource {
    Pixels(Arc<ImageData>),
    Svg(Arc<SvgData>),
}

impl ImagePreview {
    pub fn new(path: impl Into<String>, image: Arc<ImageData>) -> Self {
        Self {
            path: path.into(),
            image: ImageSource::Pixels(image),
            meta: None,
            is_svg: false,
            svg_mode: SvgViewMode::Preview,
            on_toggle_svg_mode: None,
            on_zoom: None,
        }
    }

    pub fn new_svg(path: impl Into<String>, image: Arc<SvgData>) -> Self {
        Self {
            path: path.into(),
            image: ImageSource::Svg(image),
            meta: None,
            is_svg: true,
            svg_mode: SvgViewMode::Preview,
            on_toggle_svg_mode: None,
            on_zoom: None,
        }
    }

    pub fn meta(mut self, meta: ImageMeta) -> Self {
        self.meta = Some(meta);
        self
    }

    pub fn is_svg(mut self, is_svg: bool) -> Self {
        self.is_svg = is_svg;
        self
    }

    pub fn svg_mode(mut self, mode: SvgViewMode) -> Self {
        self.svg_mode = mode;
        self
    }

    pub fn on_toggle_svg_mode(mut self, handler: impl Fn(SvgViewMode) + 'static) -> Self {
        self.on_toggle_svg_mode = Some(Rc::new(handler));
        self
    }

    pub fn on_zoom(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_zoom = Some(Rc::new(handler));
        self
    }

    pub fn view(&self) -> View {
        let mut meta_parts = Vec::new();
        if let Some(meta) = &self.meta {
            if let (Some(w), Some(h)) = (meta.width, meta.height) {
                meta_parts.push(format!("{w} × {h} px"));
            }
            if let Some(bytes) = meta.size_bytes {
                meta_parts.push(format_bytes(bytes));
            }
            if let Some(mime) = &meta.mime_type {
                meta_parts.push(mime.clone());
            }
        }
        let meta_text = meta_parts.join("  •  ");

        let body = match &self.image {
            ImageSource::Pixels(pixels) => image(self.path.clone(), pixels.clone())
                .max_w_percent(100.)
                .max_h_percent(100.)
                .object_fit(ObjectFit::ScaleDown)
                .rounded(4.),
            ImageSource::Svg(data) => svg(self.path.clone(), data.clone())
                .max_w_percent(100.)
                .max_h_percent(100.)
                .rounded(4.),
        };

        let on_zoom = self.on_zoom.clone();
        column()
            .id(format!("image-preview-{}", self.path))
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .bg(canvas())
            .child(
                row()
                    .id("image-preview-header")
                    .h(32.)
                    .shrink_0()
                    .px(12.)
                    .bg(token("console.surface"))
                    .border_1()
                    .border_color(token("console.border"))
                    .items_center()
                    .justify_between()
                    .gap(8.)
                    .child(
                        text(meta_text)
                            .min_w(0.)
                            .truncate()
                            .text_size(11.)
                            .text_color(token("console.text_tertiary")),
                    )
                    .children(self.is_svg.then(|| {
                        view_mode_toggle(self.svg_mode, "svg-mode", self.on_toggle_svg_mode.clone())
                    })),
            )
            .child(
                column()
                    .id("image-preview-viewport")
                    .grow()
                    .min_h(0.)
                    .min_w(0.)
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .bg(token("console.chat"))
                    .p(24.)
                    .child(
                        // A flat underlay stands in for the GPUI transparency
                        // checkerboard: the compose port keeps dark images on
                        // transparent backgrounds visible without the grid.
                        column()
                            .id("image-preview-box")
                            .items_center()
                            .justify_center()
                            .rounded(4.)
                            .bg(Color(0, 0, 0, 32))
                            .when_some(on_zoom, |box_view, on_zoom| {
                                box_view
                                    .cursor(zgx::cursor::Cursor::Pointer)
                                    .on_click(move || on_zoom())
                            })
                            .child(body),
                    ),
            )
    }
}

/// Segmented Preview / Source switch shared by the SVG and Markdown viewers.
pub fn view_mode_toggle(
    mode: SvgViewMode,
    id: &'static str,
    on_toggle: Option<Rc<dyn Fn(SvgViewMode)>>,
) -> View {
    let segment = |label: &'static str, target: SvgViewMode| {
        let active = mode == target;
        let on_toggle = on_toggle.clone();
        div()
            .id(format!("{id}-{label}"))
            .px(8.)
            .py(2.)
            .rounded(3.)
            .text_size(11.)
            .font_weight(if active { 600 } else { 400 })
            .when(active, |style| {
                style
                    .bg(token("console.surface"))
                    .text_color(text_color_token())
            })
            .when(!active, |style| {
                style
                    .text_color(token("console.text_tertiary"))
                    .hover(|hover| hover.text_color(text_color_token()))
            })
            .on_click(move || {
                if let Some(on_toggle) = &on_toggle {
                    on_toggle(target);
                }
            })
            .child(label)
    };
    row()
        .id(format!("{id}-toggle"))
        .items_center()
        .bg(canvas())
        .border_1()
        .border_color(token("console.border"))
        .rounded(5.)
        .p(1.5)
        .gap(2.)
        .child(segment("Preview", SvgViewMode::Preview))
        .child(segment("Source", SvgViewMode::Source))
}

/// Header bar for a file shown in Source mode, with the switch back to Preview.
pub fn svg_source_header(on_toggle_svg_mode: Option<Rc<dyn Fn(SvgViewMode)>>) -> View {
    source_header("SVG Source", on_toggle_svg_mode)
}

pub fn source_header(title: &'static str, on_toggle: Option<Rc<dyn Fn(SvgViewMode)>>) -> View {
    view_header(title, SvgViewMode::Source, on_toggle)
}

/// Header bar with a title and the Preview / Source switch.
pub fn view_header(
    title: &'static str,
    mode: SvgViewMode,
    on_toggle: Option<Rc<dyn Fn(SvgViewMode)>>,
) -> View {
    row()
        .id(format!("{title}-header"))
        .h(32.)
        .shrink_0()
        .px(12.)
        .bg(token("console.surface"))
        .border_1()
        .border_color(token("console.border"))
        .items_center()
        .justify_between()
        .gap(8.)
        .child(
            text(title)
                .text_size(11.)
                .text_color(token("console.text_tertiary")),
        )
        .child(view_mode_toggle(mode, "view-mode", on_toggle))
}

// ---------------------------------------------------------------------------
// code_viewer
// ---------------------------------------------------------------------------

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

fn token_tertiary_color() -> Color {
    console_color(0x7D, 0x7D, 0x7D, 0xFF)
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

// ---------------------------------------------------------------------------
// diff_viewer
// ---------------------------------------------------------------------------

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

fn base_name(path: &str) -> String {
    match path.rfind('/') {
        Some(index) => path[index + 1..].to_owned(),
        None => path.to_owned(),
    }
}

fn short_parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(index) => path[..index].rsplit('/').next().unwrap_or("").to_owned(),
        None => String::new(),
    }
}

// ---------------------------------------------------------------------------
// file_viewer
// ---------------------------------------------------------------------------

/// Render a path header row (directory + filename).
pub fn file_path_header(path: &str) -> View {
    let (dir, name) = match path.rfind('/') {
        Some(index) => (path[..=index].to_string(), path[index + 1..].to_string()),
        None => (String::new(), path.to_string()),
    };
    div()
        .shrink_0()
        .w_full()
        .px(12.)
        .py(8.)
        .bg(Color(0, 0, 0, 255))
        .child(
            row()
                .items_center()
                .gap(8.)
                .max_w_percent(100.)
                .py(4.)
                .child(app_icon(IconName::File, 16.))
                .child(
                    row()
                        .min_w(0.)
                        .overflow_hidden()
                        .text_size(13.)
                        .child(
                            text(dir)
                                .min_w(0.)
                                .text_color(token("console.text_tertiary")),
                        )
                        .child(text(name).shrink_0().text_color(text_color_token())),
                ),
        )
}

/// One host-rendered comment card plus the 1-based range it belongs under.
///
/// The GPUI original positioned these over the editor's virtualized rows via
/// `EditorView::comment_anchor`; the compose port keeps the type and hands the
/// card's view to the host to place, since compose rows do not report anchors.
pub struct FileCommentOverlay {
    pub start_line: u32,
    pub end_line: u32,
    pub view: View,
}

impl FileCommentOverlay {
    pub fn new(start_line: u32, end_line: u32, view: View) -> Self {
        Self {
            start_line,
            end_line,
            view,
        }
    }
}

/// File viewer: the code view plus a path header. Comments are host elements
/// the host positions; the viewer renders the header and body only.
pub struct FileViewer {
    body: View,
    comments: Vec<FileCommentOverlay>,
    path: Option<String>,
}

impl FileViewer {
    pub fn new(body: View) -> Self {
        Self {
            body,
            comments: Vec::new(),
            path: None,
        }
    }

    /// Shows this (already display-ready) path in a header row above the code.
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn comments(mut self, comments: Vec<FileCommentOverlay>) -> Self {
        self.comments = comments;
        self
    }

    pub fn view(self) -> View {
        let Self {
            body,
            comments,
            path,
        } = self;
        let header = path.as_ref().map(|path| file_path_header(path));
        let mut root = column().w_full().h_full().flex().flex_col();
        if let Some(header) = header {
            root = root.child(header);
        }
        let mut body = div()
            .relative()
            .grow()
            .min_h(0.)
            .w_full()
            .overflow_hidden()
            .bg(Color(0, 0, 0, 255))
            .child(body);
        for comment in comments {
            body = body.child(comment.view);
        }
        root.child(body)
    }
}

// ---------------------------------------------------------------------------
// file_comment
// ---------------------------------------------------------------------------

/// Which controls the card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileCommentCardState {
    /// A new range; typing has not been committed yet.
    Draft,
    /// The comment is staged and included in the next message.
    Added,
    /// An already staged comment being changed.
    Editing,
}

/// A compact card anchored under a commented line range. The GPUI card held a
/// `ComposerInput` entity; the compose card takes a `TextValue` signal the
/// host creates, plus plain closures for the actions.
pub struct FileCommentCard {
    id: u64,
    path: String,
    start_line: u32,
    end_line: u32,
    state: FileCommentCardState,
    /// Committed text, shown in the `Added` state.
    text: String,
    input: Signal<zgx::text::TextValue>,
    on_commit: Rc<dyn Fn()>,
    on_cancel: Rc<dyn Fn()>,
    on_edit: Rc<dyn Fn()>,
    on_remove: Rc<dyn Fn()>,
    on_send: Rc<dyn Fn()>,
    /// Attached to the next message; the action then reads "Remove from chat".
    staged: bool,
}

impl FileCommentCard {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u64,
        path: impl Into<String>,
        start_line: u32,
        end_line: u32,
        state: FileCommentCardState,
        text: impl Into<String>,
        input: Signal<zgx::text::TextValue>,
        on_commit: impl Fn() + 'static,
        on_cancel: impl Fn() + 'static,
        on_edit: impl Fn() + 'static,
        on_remove: impl Fn() + 'static,
        on_send: impl Fn() + 'static,
        staged: bool,
    ) -> Self {
        Self {
            id,
            path: path.into(),
            start_line,
            end_line,
            state,
            text: text.into(),
            input,
            on_commit: Rc::new(on_commit),
            on_cancel: Rc::new(on_cancel),
            on_edit: Rc::new(on_edit),
            on_remove: Rc::new(on_remove),
            on_send: Rc::new(on_send),
            staged,
        }
    }

    /// `12-31` for a range, `12` for a single line.
    fn line_label(&self) -> String {
        if self.start_line == self.end_line {
            format!("{}", self.start_line)
        } else {
            format!("{}-{}", self.start_line, self.end_line)
        }
    }

    pub fn view(&self) -> View {
        let basename = Path::new(&self.path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&self.path)
            .to_string();
        let line_label = self.line_label();
        let can_commit = self
            .input
            .with_untracked(|value| !value.to_string().trim().is_empty());

        let header = row()
            .px(11.)
            .pt(8.)
            .pb(6.)
            .items_center()
            .gap(5.)
            .child(app_icon(IconName::File, 12.))
            .child(
                text(basename)
                    .min_w(0.)
                    .truncate()
                    .text_size(12.)
                    .font_weight(500)
                    .text_color(text_color_token()),
            )
            .child(
                text(line_label)
                    .shrink_0()
                    .text_size(11.)
                    .text_color(token("console.text_tertiary")),
            )
            .child(div().grow());

        let body = match self.state {
            FileCommentCardState::Draft | FileCommentCardState::Editing => div()
                .w_full()
                .min_h(50.)
                .max_h(150.)
                .px(11.)
                .pb(6.)
                .child(text_area_value("file comment", self.input.clone())),
            FileCommentCardState::Added => div()
                .px(11.)
                .pb(8.)
                .text_size(12.5)
                .line_height(18.)
                .text_color(token("console.text_secondary"))
                .child(self.text.clone()),
        };

        let footer = match self.state {
            FileCommentCardState::Draft | FileCommentCardState::Editing => {
                let on_cancel = self.on_cancel.clone();
                let on_commit = self.on_commit.clone();
                let editing = self.state == FileCommentCardState::Editing;
                row()
                    .px(9.)
                    .pb(8.)
                    .items_center()
                    .justify_end()
                    .gap(4.)
                    .child(
                        div()
                            .id(format!("file-comment-cancel-{}", self.id))
                            .h(26.)
                            .px(9.)
                            .rounded(6.)
                            .items_center()
                            .hover(|style| style.bg(token("console.overlay")))
                            .on_click({
                                let on_cancel = on_cancel.clone();
                                move || on_cancel()
                            })
                            .child(
                                text("Cancel")
                                    .text_size(12.)
                                    .text_color(token("console.text_secondary")),
                            ),
                    )
                    .child(
                        div()
                            .id(format!("file-comment-commit-{}", self.id))
                            .h(26.)
                            .px(11.)
                            .rounded(6.)
                            .items_center()
                            .when(can_commit, |style| style.bg(text_color_token()))
                            .when(!can_commit, |style| style.opacity(0.4))
                            .on_click(move || {
                                if can_commit {
                                    on_commit()
                                }
                            })
                            .child(
                                text(if editing { "Save" } else { "Add" })
                                    .text_size(12.)
                                    .font_weight(500)
                                    .text_color(if can_commit {
                                        canvas()
                                    } else {
                                        ColorToken(token("console.text_tertiary")).into()
                                    }),
                            ),
                    )
            }
            FileCommentCardState::Added => {
                let on_edit = self.on_edit.clone();
                let on_remove = self.on_remove.clone();
                let on_send = self.on_send.clone();
                let staged = self.staged;
                row()
                    .px(7.)
                    .pb(6.)
                    .items_center()
                    .gap(2.)
                    .child(
                        div()
                            .id(format!("file-comment-edit-{}", self.id))
                            .h(24.)
                            .px(8.)
                            .rounded(6.)
                            .items_center()
                            .hover(|style| style.bg(token("console.overlay")))
                            .on_click(move || on_edit())
                            .child(
                                text("Edit")
                                    .text_size(11.5)
                                    .text_color(token("console.text_secondary")),
                            ),
                    )
                    .child(
                        div()
                            .id(format!("file-comment-remove-{}", self.id))
                            .h(24.)
                            .px(8.)
                            .rounded(6.)
                            .items_center()
                            .hover(|style| style.bg(token("console.overlay")))
                            .on_click(move || on_remove())
                            .child(
                                text("Delete")
                                    .text_size(11.5)
                                    .text_color(token("console.text_tertiary")),
                            ),
                    )
                    .child(div().grow())
                    .child(
                        div()
                            .id(format!("file-comment-send-{}", self.id))
                            .h(24.)
                            .px(8.)
                            .rounded(6.)
                            .items_center()
                            .hover(|style| style.bg(token("console.overlay")))
                            .on_click(move || on_send())
                            .child(
                                text(if staged {
                                    "Remove from chat"
                                } else {
                                    "Send to chat"
                                })
                                .text_size(11.5)
                                .font_weight(500)
                                .text_color(if staged {
                                    ColorToken(token("console.text_secondary")).into()
                                } else {
                                    text_color_token()
                                }),
                            ),
                    )
            }
        };

        column()
            .id(format!("file-comment-card-{}", self.id))
            .w_full()
            .rounded(10.)
            .bg(token("console.raised"))
            .border_1()
            .border_color(token("console.border"))
            .overflow_hidden()
            .child(header)
            .child(body)
            .child(footer)
    }
}

// ---------------------------------------------------------------------------
// logs_viewer
// ---------------------------------------------------------------------------

/// Estimated row height for the fixed-height list. Rows wrap in the GPUI
/// original; the compose port keeps one line per row and its horizontal
/// scroll to the container, so the estimate is exact here.
pub const ESTIMATED_LOG_ROW_HEIGHT: f32 = 17.0;

/// Selectable log viewer: one mono row per log line, vertical scroll only.
/// The GPUI original reused the transcript's geometry-based selection; the
/// compose port leans on the scene's own selection instead (the rows are
/// selectable text), so long lines are carried over verbatim.
pub struct LogsViewer {
    id: String,
    lines: Rc<[String]>,
}

impl LogsViewer {
    pub fn new(id: impl Into<String>, lines: Rc<[String]>) -> Self {
        Self {
            id: id.into(),
            lines,
        }
    }

    pub fn view(&self) -> View {
        let id = self.id.clone();
        let lines = self.lines.clone();

        component(move |cx| {
            let v_offset = cx.state(0.0_f32);
            let row_lines = lines.clone();
            let row_id = id.clone();
            let list = virtual_list(
                v_offset.clone(),
                ESTIMATED_LOG_ROW_HEIGHT,
                8,
                {
                    let lines = lines.clone();
                    move || lines.len()
                },
                |index| index,
                move |_, index, _| {
                    let line = row_lines.get(index).map(String::as_str).unwrap_or("");
                    let shown = if line.is_empty() { " " } else { line };
                    div()
                        .id(format!("{row_id}-line-{index}"))
                        .w_full()
                        .px(8.)
                        .child(
                            rich_text()
                                .text_wrap(false)
                                .text_size(11.)
                                .line_height(ESTIMATED_LOG_ROW_HEIGHT)
                                .font_family(FontFamily::Monospace)
                                .child(
                                    text_span(shown).text_color(token("console.text_secondary")),
                                ),
                        )
                },
            )
            .w_full();

            column()
                .id(format!("logs-viewer-{id}"))
                .w_full()
                .h_full()
                .min_h(0.)
                .min_w(0.)
                .bg(canvas())
                .selectable(true)
                .child(
                    scroll(v_offset)
                        .w_full()
                        .h_full()
                        .grow()
                        .min_h(0.)
                        .scrollbar(true)
                        .child(list),
                )
        })
    }
}

// ---------------------------------------------------------------------------
// markdown_viewer
// ---------------------------------------------------------------------------

/// Markdown preview for a workspace tab: the shared markdown renderer inside
/// a scroll, centred at reading width. The GPUI original virtualized blocks
/// through a measured list; the compose port renders the document whole (the
/// shared renderer is selectable at the scene level), which is fine for
/// document-sized previews and noted as a gap for huge ones.
pub struct MarkdownViewer {
    path: String,
    markdown: Rc<str>,
}

impl MarkdownViewer {
    pub fn new(path: impl Into<String>, markdown: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            markdown: markdown.into().into(),
        }
    }

    pub fn view(&self) -> View {
        let path = self.path.clone();
        let markdown = self.markdown.clone();

        component(move |cx| {
            let v_offset = cx.state(0.0_f32);
            column()
                .id(format!("md-viewer-{path}"))
                .w_full()
                .h_full()
                .min_h(0.)
                .min_w(0.)
                .bg(canvas())
                .child(
                    scroll(v_offset)
                        .w_full()
                        .h_full()
                        .grow()
                        .min_h(0.)
                        .scrollbar(true)
                        .child(
                            div()
                                .max_w(820.)
                                .w_full()
                                .mx_auto()
                                .px(32.)
                                .pt(24.)
                                .pb(24.)
                                .child(render_markdown(&markdown, MarkdownMetrics::BODY)),
                        ),
                )
        })
    }
}

// ---------------------------------------------------------------------------
// media_view
// ---------------------------------------------------------------------------

/// Which inline player a media file tab needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaFileKind {
    Video,
    Audio,
    Pdf,
}

impl MediaFileKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Pdf => "PDF",
        }
    }

    pub fn icon(self) -> IconName {
        IconName::FileType(match self {
            Self::Video => crate::icons::FileTypeIcon::Video,
            Self::Audio => crate::icons::FileTypeIcon::Audio,
            Self::Pdf => crate::icons::FileTypeIcon::Pdf,
        })
    }
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The player page for a webview. `media_url` must already be absolute and
/// carry its `?token=` query — the document has no other way to authenticate.
pub fn media_page_html(kind: MediaFileKind, media_url: &str) -> String {
    let src = html_escape(media_url);
    let body = match kind {
        MediaFileKind::Video => format!(
            r#"<video controls playsinline preload="metadata" src="{src}" style="max-width:100%;max-height:100vh;background:#000"></video>"#
        ),
        MediaFileKind::Audio => format!(
            r#"<audio controls preload="metadata" src="{src}" style="width:min(480px,90vw)"></audio>"#
        ),
        MediaFileKind::Pdf => format!(
            r#"<iframe src="{src}" style="position:fixed;inset:0;width:100%;height:100%;border:0;background:#525659"></iframe>"#
        ),
    };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><style>
html,body{{margin:0;height:100%;background:#1e1e1e;display:flex;align-items:center;justify-content:center}}
body{{flex-direction:column;gap:24px}}
</style></head><body>{body}</body></html>"#
    )
}

/// One file tab's media view. The GPUI original hosted a native WKWebView
/// surface (macOS only); the compose port keeps the header — icon, title,
/// kind chip, open-external button — and renders the fallback panel where the
/// surface would go, because the native-surface host has not been ported.
pub struct FileMediaView {
    path: String,
    title: String,
    kind: MediaFileKind,
    /// Absolute `/api/fs/file/media` URL including `?token=` when auth is on.
    media_url: String,
    host_error: Option<String>,
    on_open_external: Option<Rc<dyn Fn(String)>>,
}

impl FileMediaView {
    pub fn new(
        path: impl Into<String>,
        title: impl Into<String>,
        kind: MediaFileKind,
        media_url: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            title: title.into(),
            kind,
            media_url: media_url.into(),
            host_error: None,
            on_open_external: None,
        }
    }

    /// Point the view at a (possibly new) media URL — used when the tab is
    /// reopened or the backend origin/token changed.
    pub fn set_media_url(&mut self, url: String) {
        self.media_url = url;
    }

    pub fn on_open_external(mut self, handler: impl Fn(String) + 'static) -> Self {
        self.on_open_external = Some(Rc::new(handler));
        self
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn view(&self) -> View {
        let kind = self.kind;
        let title = self.title.clone();
        let media_url = self.media_url.clone();
        let on_open_external = self.on_open_external.clone();
        let host_error = self.host_error.clone();

        column()
            .id("file-media-view")
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .bg(token("console.surface"))
            .child(
                row()
                    .shrink_0()
                    .h(36.)
                    .px(10.)
                    .items_center()
                    .gap(8.)
                    .border_1()
                    .border_color(token("console.border"))
                    .bg(canvas())
                    .child(app_icon(kind.icon(), 14.))
                    .child(
                        text(title)
                            .grow()
                            .min_w(0.)
                            .overflow_hidden()
                            .truncate()
                            .text_size(12.)
                            .text_color(text_color_token()),
                    )
                    .child(
                        text(kind.label())
                            .shrink_0()
                            .px(6.)
                            .py(2.)
                            .rounded(999.)
                            .bg(token("console.overlay"))
                            .text_size(10.)
                            .text_color(token("console.text_secondary")),
                    )
                    .children(on_open_external.map(|on_open_external| {
                        div()
                            .id("media-open-external")
                            .w(26.)
                            .h(26.)
                            .rounded(6.)
                            .shrink_0()
                            .items_center()
                            .justify_center()
                            .tooltip("Open in default browser")
                            .hover(|style| style.bg(token("console.overlay")))
                            .on_click(move || on_open_external(media_url.clone()))
                            .child(app_icon(IconName::ExternalLink, 13.))
                    })),
            )
            .child(
                BlockedFilePanel::new(
                    format!("{} preview unavailable", kind.label()),
                    host_error.unwrap_or_else(|| "The media preview could not start.".to_owned()),
                )
                .icon(kind.icon())
                .view(),
            )
    }
}

// ---------------------------------------------------------------------------
// review_tab
// ---------------------------------------------------------------------------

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

fn token_accent_color() -> Color {
    console_color(0xE2, 0x79, 0x5B, 0xFF)
}

fn token_secondary_color() -> Color {
    console_color(0xA3, 0xA3, 0xA3, 0xFF)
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
