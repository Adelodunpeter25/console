//! Markdown blocks for the zgx transcript: prefix parsing plus one selectable
//! `rich_text` node per block. The scene's own selection painting supplies the
//! highlight; highlights are read back only by [`selection_highlights`], which
//! needs a live `WindowContext`.

use zgx::{
    compose::{ViewHandle, prelude::*},
    scene::Rect,
    theme::{ColorToken, token},
};
use zgx_desktop::WindowContext;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownBlockKind {
    Paragraph,
    Heading { level: u8 },
    Code { language: Option<String> },
    ListItem { ordered: Option<u64> },
    Quote,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownBlock {
    pub kind: MarkdownBlockKind,
    pub text: String,
}

/// Parse the block prefixes we support: `#` headings, fenced code, bullets and
/// numbered items, and `>` quotes. Everything else is a paragraph; adjacent
/// lines of the same block join with a newline.
pub fn parse_blocks(markdown: &str) -> Vec<MarkdownBlock> {
    let mut blocks: Vec<MarkdownBlock> = Vec::new();
    let mut fence: Option<(String, Option<String>)> = None;
    let mut code = String::new();

    for line in markdown.lines() {
        let line = line.trim_end();
        if let Some((marker, _)) = &fence {
            if line.trim_start().starts_with(marker.as_str()) {
                blocks.push(MarkdownBlock {
                    kind: MarkdownBlockKind::Code {
                        language: fence.take().and_then(|(_, language)| language),
                    },
                    text: std::mem::take(&mut code),
                });
            } else {
                push_line(&mut code, line);
            }
            continue;
        }

        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("```")
            .or_else(|| trimmed.strip_prefix("~~~"))
        {
            let language = rest.trim();
            fence = Some((
                trimmed[..3].to_owned(),
                (!language.is_empty()).then(|| language.to_owned()),
            ));
            continue;
        }

        let (kind, text) = classify(trimmed);
        if blocks
            .last()
            .is_some_and(|last| same_block(&last.kind, &kind))
        {
            let last = blocks.last_mut().expect("a matching block exists");
            push_line(&mut last.text, text);
        } else {
            blocks.push(MarkdownBlock {
                kind,
                text: text.to_owned(),
            });
        }
    }

    if fence.is_some() {
        blocks.push(MarkdownBlock {
            kind: MarkdownBlockKind::Code {
                language: fence.and_then(|(_, language)| language),
            },
            text: code,
        });
    }
    blocks
}

/// One selectable root, so every block shares one selection and the theme's
/// `selection`, `selection.text` and `selection.radius` tokens. Text nodes are
/// named `md-text-{index}` for [`selection_highlights`].
pub fn render_blocks(blocks: Vec<MarkdownBlock>) -> View {
    let mut root = div()
        .id("console-markdown")
        .w_full()
        .min_w(0.)
        .flex()
        .flex_col()
        .gap(8.)
        .text_size(13.)
        .line_height(19.)
        .text_color(token("console.text"))
        .selectable(true);
    for (index, block) in blocks.into_iter().enumerate() {
        root = root.child(render_block(index, block));
    }
    root
}

/// Name of the selectable text node for block `index`.
pub fn text_node_id(index: usize) -> String {
    format!("md-text-{index}")
}

/// Highlight rectangles for the first `block_count` text nodes, from the live
/// scene. Only call this with a `WindowContext` and the handle returned by
/// mounting [`render_blocks`]; a plain compose tree has no scene to read.
pub fn selection_highlights(
    cx: &WindowContext,
    view: &ViewHandle,
    block_count: usize,
) -> Vec<Vec<Rect>> {
    let scene = cx.ui.scene.borrow();
    (0..block_count)
        .map(|index| {
            let Some(node) = view.find(&text_node_id(index)) else {
                return Vec::new();
            };
            let Some(text) = scene.children(node).first().copied() else {
                return Vec::new();
            };
            scene
                .text_highlight(text)
                .map_or_else(Vec::new, |highlight| highlight.rects.clone())
        })
        .collect()
}

fn push_line(target: &mut String, line: &str) {
    if !target.is_empty() {
        target.push('\n');
    }
    target.push_str(line);
}

fn classify(line: &str) -> (MarkdownBlockKind, &str) {
    if line == ">" {
        return (MarkdownBlockKind::Quote, "");
    }
    if let Some(rest) = line.strip_prefix('>') {
        return (
            MarkdownBlockKind::Quote,
            rest.strip_prefix(' ').unwrap_or(rest),
        );
    }

    let bytes = line.as_bytes();
    let mut hashes = 0;
    while hashes < bytes.len() && bytes[hashes] == b'#' && hashes < 6 {
        hashes += 1;
    }
    if hashes > 0 && bytes.get(hashes) == Some(&b' ') {
        return (
            MarkdownBlockKind::Heading {
                level: hashes as u8,
            },
            &line[hashes + 1..],
        );
    }

    if let Some(rest) = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "))
    {
        return (MarkdownBlockKind::ListItem { ordered: None }, rest);
    }
    let digits = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits > 0
        && digits <= 9
        && bytes.get(digits) == Some(&b'.')
        && bytes.get(digits + 1) == Some(&b' ')
        && let Ok(number) = line[..digits].parse::<u64>()
    {
        return (
            MarkdownBlockKind::ListItem {
                ordered: Some(number),
            },
            &line[digits + 2..],
        );
    }

    (MarkdownBlockKind::Paragraph, line)
}

fn same_block(left: &MarkdownBlockKind, right: &MarkdownBlockKind) -> bool {
    matches!(
        (left, right),
        (MarkdownBlockKind::Paragraph, MarkdownBlockKind::Paragraph)
            | (MarkdownBlockKind::Quote, MarkdownBlockKind::Quote)
    )
}

fn render_block(index: usize, block: MarkdownBlock) -> View {
    let id = text_node_id(index);
    match block.kind {
        MarkdownBlockKind::Paragraph => {
            paragraph(id, block.text, ColorToken(token("console.text"))).into()
        }
        MarkdownBlockKind::Heading { level } => {
            let (size, weight) = match level {
                1 => (19., 700),
                2 => (17., 700),
                3 => (15., 600),
                4..=6 => (13., 600),
                _ => unreachable!(),
            };
            rich_text()
                .id(id)
                .w_full()
                .min_w(0.)
                .text_wrap(true)
                .child(
                    text_span(block.text)
                        .text_size(size)
                        .font_weight(weight)
                        .text_color(tok::TEXT_PRIMARY),
                )
                .into()
        }
        MarkdownBlockKind::Code { language } => {
            let mut shell = div()
                .id(format!("md-code-{index}"))
                .w_full()
                .min_w(0.)
                .rounded(6.)
                .border_1()
                .border_color(tok::BORDER)
                .bg(tok::SURFACE_RAISED)
                .overflow_hidden();
            if let Some(language) = language.filter(|language| !language.is_empty()) {
                shell = shell.child(
                    div()
                        .px(10.)
                        .pt(5.)
                        .selectable(false)
                        .text_size(10.)
                        .text_color(tok::TEXT_TERTIARY)
                        .child(language.to_ascii_lowercase()),
                );
            }
            shell
                .child(
                    div().px(10.).py(6.).child(
                        paragraph(id, block.text, tok::TEXT_SECONDARY)
                            .text_wrap(false)
                            .font_family(FontFamily::Monospace),
                    ),
                )
                .into()
        }
        MarkdownBlockKind::ListItem { ordered } => {
            let marker = match ordered {
                None => "•".to_owned(),
                Some(number) => format!("{number}."),
            };
            row()
                .w_full()
                .min_w(0.)
                .gap(8.)
                .items_start()
                .child(
                    rich_text()
                        .w(if ordered.is_some() { 24. } else { 14. })
                        .shrink_0()
                        .selectable(false)
                        .text_color(tok::TEXT_TERTIARY)
                        .child(text_span(marker)),
                )
                .child(paragraph(id, block.text, ColorToken(token("console.text"))))
                .into()
        }
        MarkdownBlockKind::Quote => row()
            .w_full()
            .min_w(0.)
            .gap(10.)
            .child(div().w(2.).shrink_0().rounded(2.).bg(tok::BORDER))
            .child(
                paragraph(id, block.text, ColorToken(token("console.text_secondary"))).italic(true),
            )
            .into(),
    }
}

fn paragraph(id: String, text: String, color: ColorToken) -> RichTextView {
    rich_text()
        .id(id)
        .w_full()
        .min_w(0.)
        .text_wrap(true)
        .child(text_span(text).text_color(color))
}
