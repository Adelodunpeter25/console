//! [`super::parser::BlockTree`] → zgx views, ported from the GPUI `render.rs`.
//!
//! zgx rich-text spans stand in for GPUI's flattened `TextRun`s, and the
//! paint-only washes (inline code, selection) become span styling or the
//! renderer's own containers. One rich-text root per block keeps layout at one
//! measured node and one shaping pass per block.

use std::collections::HashSet;
use std::rc::Rc;

use zgx::{
    compose::{View, prelude::*},
    platform::PlatformService,
    reactive::Signal,
    theme::{ColorToken, token},
};

use crate::icons::{IconName, app_icon};

use super::{
    highlight::{capture_color, github_color},
    math::format_math,
    parser::*,
    selection::*,
};

//
// Render — from the GPUI `render.rs`, with zgx rich-text spans standing in
// for the flattened `TextRun`s and the paint-only washes.
//

// Everything in this block participates in measurement, so these are the only
// numbers that can change a transcript row's height.

/// Paragraph and inline metrics for one text scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub text_size: f32,
    pub line_height: f32,
    pub code_text_size: f32,
    pub code_line_height: f32,
    /// Vertical gap between sibling blocks.
    pub block_gap: f32,
}

impl Metrics {
    /// Assistant response scale, matching the transcript's body text.
    pub const BODY: Self = Self {
        text_size: 12.5,
        line_height: 20.0,
        code_text_size: 12.5,
        code_line_height: 18.5,
        block_gap: 10.0,
    };

    /// User-message scale.
    pub const USER_MESSAGE: Self = Self {
        text_size: 14.0,
        line_height: 20.0,
        code_text_size: 12.5,
        code_line_height: 18.5,
        block_gap: 10.0,
    };

    /// Compact scale for tool output and other secondary detail.
    pub const COMPACT: Self = Self {
        text_size: 11.5,
        line_height: 17.0,
        code_text_size: 10.5,
        code_line_height: 16.0,
        block_gap: 6.0,
    };
}

/// Heading scale relative to body text, by level.
fn heading_metrics(level: u8, metrics: &Metrics) -> (f32, f32, u16) {
    let (scale, weight) = match level {
        1 => (1.45, 700),
        2 => (1.28, 700),
        3 => (1.14, 600),
        4 => (1.05, 600),
        _ => (1.0, 600),
    };
    let size = (metrics.text_size * scale).round();
    (size, (size * 1.42).round(), weight)
}

/// Colors for markdown paint. zgx resolves theme tokens at render time, so a
/// palette here is the token names rather than resolved colors, plus the
/// light/dark flag the syntax theme choice needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub is_dark: bool,
}

impl Palette {
    pub fn text(self) -> ColorToken {
        ColorToken(token("console.text"))
    }

    pub fn secondary(self) -> ColorToken {
        ColorToken(token("console.text_secondary"))
    }

    pub fn tertiary(self) -> ColorToken {
        ColorToken(token("console.text_tertiary"))
    }

    pub fn ghost(self) -> ColorToken {
        ColorToken(token("console.text_ghost"))
    }

    pub fn border(self) -> ColorToken {
        ColorToken(token("console.border"))
    }

    pub fn inset(self) -> ColorToken {
        ColorToken(token("console.raised"))
    }

    pub fn overlay(self) -> ColorToken {
        ColorToken(token("console.overlay"))
    }

    pub fn accent(self) -> ColorToken {
        ColorToken(token("console.accent"))
    }
}

/// What a render needs from its mount point: metrics, the mount's clipboard
/// service, and the per-block copy feedback signal.
#[derive(Clone)]
pub struct Ctx {
    pub metrics: Metrics,
    pub palette: Palette,
    pub platform: Option<Rc<PlatformService>>,
    pub copied: Option<Signal<HashSet<String>>>,
}

/// Inline runs as zgx spans: one styled span per run, links tinted with the
/// accent and given an `href` so zgx's own link menu opens them, inline code
/// washed like the GPUI paint-only wash.
fn inline_spans(runs: &[InlineRun], palette: &Palette) -> Vec<TextSpan> {
    runs.iter()
        .filter(|run| !run.text.is_empty())
        .map(|run| {
            let linked = run.style.link.is_some();
            let mut span = text_span(if run.style.math {
                format_math(&run.text)
            } else {
                run.text.clone()
            })
            .text_color(if linked {
                palette.accent()
            } else if run.style.math {
                palette.secondary()
            } else {
                palette.text()
            });
            if run.style.code {
                span = span
                    .font_family(FontFamily::Monospace)
                    .background(palette.overlay())
                    .padding(2.5, 1.5)
                    .radius(4.);
            }
            if run.style.bold {
                span = span.font_weight(700);
            }
            if run.style.italic {
                span = span.italic(true);
            }
            if run.style.strikethrough {
                span = span.strikethrough(Decoration::new(1.));
            }
            if let Some(url) = &run.style.link {
                span = span.href(url.clone());
            }
            span
        })
        .collect()
}

/// A paragraph of inline runs as one selectable rich-text root.
fn paragraph(
    id: impl Into<String>,
    runs: &[InlineRun],
    metrics: &Metrics,
    palette: &Palette,
) -> View {
    rich_text()
        .id(id)
        .w_full()
        .min_w(0.)
        .text_wrap(true)
        .text_size(metrics.text_size)
        .line_height(metrics.line_height)
        .text_color(palette.text())
        .children(inline_spans(runs, palette))
        .into()
}

/// Render a markdown body. Returns `None` when it has no content.
pub fn markdown(view: &MarkdownView, metrics: Metrics) -> Option<View> {
    let blocks = view.tree().blocks.clone();
    if blocks.is_empty() {
        return None;
    }
    let palette = Palette { is_dark: true };
    Some(component(move |cx| {
        let copied = cx.state(HashSet::new());
        let platform = cx.try_service::<PlatformService>();
        let ctx = Ctx {
            metrics,
            palette,
            platform,
            copied: Some(copied),
        };
        let mut root = column()
            .id("console-markdown")
            .w_full()
            .min_w(0.)
            .flex()
            .flex_col()
            .gap(metrics.block_gap)
            .text_size(metrics.text_size)
            .line_height(metrics.line_height)
            .text_color(palette.text())
            .selectable(true);
        for (index, top) in blocks.iter().enumerate() {
            root = root.child(render_block(&top.block, index, &ctx));
        }
        root
    }))
}

/// Convenience helper to parse and render a markdown string into a styled
/// view tree.
pub fn render_markdown(text: &str, metrics: Metrics) -> View {
    let mut view = MarkdownView::new();
    view.set_text(text);
    markdown(&view, metrics).unwrap_or_else(|| {
        div()
            .text_size(metrics.text_size)
            .line_height(metrics.line_height)
            .text_color(ColorToken(token("console.text")))
            .child(text.to_owned())
    })
}

/// Render a single top-level markdown block by index for virtualized lists.
pub fn render_markdown_block(
    view: &MarkdownView,
    block_ix: usize,
    metrics: Metrics,
) -> Option<View> {
    let block = view.get_block(block_ix)?.clone();
    let palette = Palette { is_dark: true };
    Some(component(move |cx| {
        let ctx = Ctx {
            metrics,
            palette,
            platform: cx.try_service::<PlatformService>(),
            copied: Some(cx.state(HashSet::new())),
        };
        render_block(&block, block_ix, &ctx)
    }))
}

fn render_block(block: &Block, index: usize, ctx: &Ctx) -> View {
    match block {
        Block::Paragraph { runs } => {
            paragraph(text_node_id(index), runs, &ctx.metrics, &ctx.palette)
        }
        Block::Heading { level, runs } => {
            let (size, line_height, weight) = heading_metrics(*level, &ctx.metrics);
            rich_text()
                .id(text_node_id(index))
                .w_full()
                .min_w(0.)
                .text_wrap(true)
                .text_color(ctx.palette.text())
                .children(
                    inline_spans(runs, &ctx.palette)
                        .into_iter()
                        .map(|span| {
                            span.text_size(size)
                                .line_height(line_height)
                                .font_weight(weight)
                        })
                        .collect::<Vec<_>>(),
                )
                .into()
        }
        Block::CodeBlock { language, code } => {
            render_code_block(index, language.as_deref(), code, ctx)
        }
        Block::BlockQuote { children } => {
            let mut rendered = column()
                .w_full()
                .min_w(0.)
                .flex()
                .flex_col()
                .gap(ctx.metrics.block_gap * 0.6);
            for (child_index, child) in children.iter().enumerate() {
                rendered = rendered.child(render_block(child, child_index, ctx));
            }
            row()
                .w_full()
                .min_w(0.)
                .gap(10.)
                .child(div().w(2.).shrink_0().rounded(2.).bg(ctx.palette.border()))
                .child(rendered.text_color(ctx.palette.secondary()))
        }
        Block::List {
            ordered_start,
            items,
        } => render_list(index, *ordered_start, items, ctx),
        Block::Table {
            header,
            rows,
            align,
        } => render_table(header, rows, align, ctx),
        Block::Rule => div()
            .w_full()
            .h(1.)
            .my(4.)
            .shrink_0()
            .bg(ctx.palette.border()),
        Block::Image { url, alt } => render_image(index, url, alt, ctx),
        Block::Math { latex } => div()
            .w_full()
            .min_w(0.)
            .flex()
            .justify_center()
            .text_color(ctx.palette.secondary())
            .child(
                rich_text()
                    .id(math_node_id(index))
                    .text_wrap(true)
                    .font_family(FontFamily::Monospace)
                    .text_size(ctx.metrics.text_size * 1.25)
                    .child(
                        text_span(format_math(latex.trim())).text_color(ctx.palette.secondary()),
                    ),
            ),
    }
}

fn render_list(index: usize, ordered_start: Option<u64>, items: &[ListItem], ctx: &Ctx) -> View {
    let marker_width = if ordered_start.is_some() { 22. } else { 14. };
    let mut list = column()
        .id(list_node_id(index))
        .w_full()
        .min_w(0.)
        .flex()
        .flex_col()
        .gap(ctx.metrics.block_gap * 0.5);
    for (item_index, item) in items.iter().enumerate() {
        let marker = match (ordered_start, item.task) {
            (_, Some(checked)) => checkbox(checked, ctx),
            (Some(start), None) => {
                marker_text(format!("{}.", start + item_index as u64), marker_width, ctx)
            }
            (None, None) => marker_text("•".to_owned(), marker_width, ctx),
        };
        let mut blocks = column()
            .w_full()
            .min_w(0.)
            .flex()
            .flex_col()
            .gap(ctx.metrics.block_gap * 0.6);
        for (child_index, block) in item.blocks.iter().enumerate() {
            blocks = blocks.child(render_block(block, child_index, ctx));
        }
        list = list.child(
            row()
                .w_full()
                .min_w(0.)
                .gap(0.)
                .items_start()
                .child(marker)
                .child(blocks.flex_grow(1.)),
        );
    }
    list
}

/// A list marker. Markers are not selectable: they are generated ornament,
/// not content the user typed.
fn marker_text(label: String, width: f32, ctx: &Ctx) -> View {
    rich_text()
        .w(width)
        .shrink_0()
        .selectable(false)
        .text_size(ctx.metrics.text_size)
        .line_height(ctx.metrics.line_height)
        .text_color(ctx.palette.tertiary())
        .child(text_span(label))
        .into()
}

fn checkbox(checked: bool, ctx: &Ctx) -> View {
    let box_size = (ctx.metrics.text_size * 0.92).round();
    let mut box_view = div()
        .w(box_size)
        .h(box_size)
        .my(((ctx.metrics.line_height - box_size) / 2.).max(0.))
        .shrink_0()
        .rounded(3.)
        .border(1.)
        .border_color(if checked {
            ctx.palette.accent()
        } else {
            ctx.palette.border()
        })
        .flex()
        .items_center()
        .justify_center();
    if checked {
        box_view = box_view.bg(ctx.palette.accent()).child(
            row()
                .text_color(ColorToken(token("console.text")))
                .child(app_icon(IconName::Check, box_size - 4.)),
        );
    }
    box_view
}

/// An inline image. This crate has no image decoder, so the block renders as
/// a framed placeholder with the destination and its alt caption — the same
/// information the GPUI renderer shows while an image loads.
fn render_image(index: usize, url: &str, alt: &str, ctx: &Ctx) -> View {
    column()
        .id(image_node_id(index))
        .w_full()
        .min_w(0.)
        .items_center()
        .gap(4.)
        .child(
            row()
                .max_w(320.)
                .px(10.)
                .py(8.)
                .rounded(6.)
                .border(1.)
                .border_color(ctx.palette.border())
                .bg(ctx.palette.inset())
                .gap(6.)
                .items_center()
                .text_size(11.)
                .text_color(ctx.palette.tertiary())
                .child(app_icon(
                    IconName::FileType(crate::icons::FileTypeIcon::Image),
                    13.,
                ))
                .child(
                    text(url.to_owned())
                        .min_w(0.)
                        .truncate()
                        .text_color(ctx.palette.tertiary()),
                ),
        )
        .when(!alt.trim().is_empty(), |placeholder| {
            placeholder.child(
                text(alt.to_owned())
                    .text_size(ctx.metrics.text_size - 2.)
                    .text_align(TextAlign::Center)
                    .text_color(ctx.palette.ghost()),
            )
        })
}

/// A fenced code block: language header with a copy button, then the source
/// syntax-coloured one line per rich-text root.
fn render_code_block(index: usize, language: Option<&str>, code: &str, ctx: &Ctx) -> View {
    let registry = syntax::LanguageRegistry::builtin();
    let lang = language.and_then(|tag| {
        registry
            .for_name(tag)
            .or_else(|| registry.for_extension(tag))
    });

    let id = code_node_id(index);
    let copy_text = code.to_owned();
    let copy_platform = ctx.platform.clone();
    let copy_copied = ctx.copied.clone();
    let copied_id = id.clone();
    let copied = ctx
        .copied
        .as_ref()
        .is_some_and(|copied| copied.get().contains(&copied_id));

    let mut header = row()
        .w_full()
        .h(28.)
        .shrink_0()
        .pl(10.)
        .pr(2.)
        .gap(6.)
        .items_center()
        .justify_between()
        .border(1.)
        .border_color(ctx.palette.border())
        .bg(ctx.palette.overlay())
        .text_size(10.)
        .font_weight(600)
        .text_color(ctx.palette.ghost());
    header = header.child(
        row()
            .grow()
            .min_w(0.)
            .when_some(
                language.filter(|language| !language.is_empty()),
                |label_row, label| label_row.child(text(label.to_ascii_lowercase())),
            ),
    );
    header = header.child(
        text(if copied { "Copied" } else { "Copy" })
            .h(20.)
            .px(6.)
            .rounded(5.)
            .text_size(10.)
            .text_color(ctx.palette.ghost())
            .tooltip("Copy code")
            .hover(|style| style.bg(ctx.palette.overlay()))
            .on_click(move || {
                if let Some(platform) = &copy_platform {
                    platform.0.set_clipboard_text(copy_text.clone());
                }
                if let Some(copied) = &copy_copied {
                    let mut set = copied.get();
                    set.insert(copied_id.clone());
                    copied.set(set);
                }
            }),
    );

    let mut body = column()
        .w_full()
        .min_w(0.)
        .px(10.)
        .py(8.)
        .gap(0.)
        .text_size(ctx.metrics.code_text_size)
        .line_height(ctx.metrics.code_line_height)
        .text_color(ctx.palette.secondary());
    for (line_index, line) in code.split('\n').enumerate() {
        body = body.child(code_line(
            code_line_node_id(index, line_index),
            line,
            lang,
            ctx,
        ));
    }

    column()
        .id(id)
        .w_full()
        .min_w(0.)
        .rounded(8.)
        .border(1.)
        .border_color(ctx.palette.border())
        .bg(ctx.palette.inset())
        .overflow_hidden()
        .child(header)
        .child(body)
}

/// One source line as coloured spans, tree-sitter/lumis highlighting through
/// the `syntax` crate.
fn code_line(id: String, line: &str, lang: Option<&'static syntax::Language>, ctx: &Ctx) -> View {
    let mut spans: Vec<TextSpan> = Vec::new();
    if line.is_empty() {
        spans.push(text_span(" "));
    } else if let Some(lang) = lang {
        let highlighted =
            syntax::highlight_themed(line, Some(lang), 0, Some(syntax::ThemePreset::GitHubDark));
        let chars: Vec<char> = line.chars().collect();
        let to_char = |offset: usize| offset.min(chars.len());
        for span in highlighted.spans {
            let start = to_char(span.start);
            let end = to_char(span.end);
            if start >= end {
                continue;
            }
            let text: String = chars[start..end].iter().collect();
            let color = span
                .color
                .map(|(red, green, blue)| github_color(red, green, blue))
                .unwrap_or_else(|| capture_color(span.capture));
            spans.push(text_span(text).text_color(color));
        }
    } else {
        spans.push(text_span(line.to_owned()).text_color(ctx.palette.secondary()));
    }
    rich_text()
        .id(id)
        .w_full()
        .min_w(0.)
        .text_wrap(false)
        .font_family(FontFamily::Monospace)
        .text_size(ctx.metrics.code_text_size)
        .line_height(ctx.metrics.code_line_height)
        .text_color(ctx.palette.secondary())
        .children(spans)
        .into()
}

fn render_table(
    header: &[Vec<InlineRun>],
    rows: &[Vec<Vec<InlineRun>>],
    align: &[TableAlign],
    ctx: &Ctx,
) -> View {
    let columns = header
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    if columns == 0 {
        return div();
    }
    let widths = column_widths(header, rows, columns);

    let mut table = column()
        .w_full()
        .min_w(0.)
        .rounded(8.)
        .border(1.)
        .border_color(ctx.palette.border())
        .overflow_hidden();
    if !header.is_empty() {
        table = table
            .child(table_row(header, &widths, align, ctx, 600, true).bg(ctx.palette.overlay()));
    }
    for (row_index, row_cells) in rows.iter().enumerate() {
        table = table.child(table_row(
            row_cells,
            &widths,
            align,
            ctx,
            400,
            row_index + 1 < rows.len(),
        ));
    }
    table
}

fn table_row(
    cells: &[Vec<InlineRun>],
    widths: &[f32],
    align: &[TableAlign],
    ctx: &Ctx,
    weight: u16,
    divider: bool,
) -> View {
    let mut row = row().w_full().min_w(0.).items_start();
    if divider {
        row = row.border(1.).border_color(ctx.palette.border());
    }
    for (index, cell) in cells.iter().enumerate() {
        let alignment = align.get(index).copied().unwrap_or_default();
        let mut cell_view = column()
            .w_percent(widths.get(index).copied().unwrap_or(0.0) * 100.)
            .min_w(0.)
            .px(9.)
            .py(6.);
        cell_view = match alignment {
            TableAlign::Left => cell_view,
            TableAlign::Center => cell_view.items_center(),
            TableAlign::Right => cell_view.items_end(),
        };
        row = row.child(
            cell_view.child(
                rich_text()
                    .w_full()
                    .min_w(0.)
                    .text_wrap(true)
                    .text_size(ctx.metrics.text_size - 0.5)
                    .line_height(ctx.metrics.line_height - 2.)
                    .text_color(ctx.palette.text())
                    .children(
                        inline_spans(cell, &ctx.palette)
                            .into_iter()
                            .map(|span| span.font_weight(weight))
                            .collect::<Vec<_>>(),
                    ),
            ),
        );
    }
    row
}

/// Content-proportional column widths as fractions of the table, floored so a
/// narrow column stays readable. Ported verbatim.
fn column_widths(
    header: &[Vec<InlineRun>],
    rows: &[Vec<Vec<InlineRun>>],
    columns: usize,
) -> Vec<f32> {
    const MIN_FRACTION_SCALE: f32 = 0.55;

    let mut content = vec![0.0f32; columns];
    let mut note = |index: usize, cell: &Vec<InlineRun>| {
        if let Some(slot) = content.get_mut(index) {
            let length = cell
                .iter()
                .map(|run| run.text.chars().count())
                .sum::<usize>();
            *slot = slot.max(length as f32);
        }
    };

    for (index, cell) in header.iter().enumerate() {
        note(index, cell);
    }
    for row in rows {
        for (index, cell) in row.iter().enumerate() {
            note(index, cell);
        }
    }

    let sum = content.iter().sum::<f32>();
    if sum == 0.0 || columns == 0 {
        return vec![1.0 / columns.max(1) as f32; columns];
    }

    let even = 1.0 / columns as f32;
    let floor = even * MIN_FRACTION_SCALE;

    let mut widths = content
        .iter()
        .map(|&value| floor.max(value / sum))
        .collect::<Vec<_>>();

    let adjusted_sum = widths.iter().sum::<f32>();
    if adjusted_sum > 0.0 {
        for width in &mut widths {
            *width /= adjusted_sum;
        }
    }
    widths
}

//
// The view handle, mirroring the GPUI `MarkdownView`.
//

/// A markdown body: parse state plus the render entry points. `set_text`
/// streams incrementally, exactly as the GPUI view does.
pub struct MarkdownView {
    parser: IncrementalParser,
}

impl Default for MarkdownView {
    fn default() -> Self {
        Self::new()
    }
}

impl MarkdownView {
    pub fn new() -> Self {
        Self {
            parser: IncrementalParser::new(),
        }
    }

    /// Point the view at `text`. Appends reparse incrementally; any other
    /// change falls back to a full reparse.
    pub fn set_text(&mut self, text: &str) {
        self.parser.set_text(text);
    }

    pub fn text(&self) -> &str {
        self.parser.text()
    }

    pub fn tree(&self) -> &BlockTree {
        self.parser.tree()
    }

    pub fn blocks(&self) -> impl Iterator<Item = &TopBlock> {
        self.parser.tree().blocks.iter()
    }

    pub fn get_block(&self, index: usize) -> Option<&Block> {
        self.parser.tree().blocks.get(index).map(|top| &top.block)
    }
}
