//! The previous module's simple prefix parser, kept for its remaining callers
//! (`viewer.rs` and `workspace.rs`). The GPUI module tree has no counterpart:
//! it renders through [`super::render`]'s palette and layout.

use zgx::compose::prelude::*;

use super::{parser::push_line, render::Palette};

//
// Compatibility layer: the simple prefix parser the previous version of this
// module exposed. `viewer.rs` and `workspace.rs` still call
// `parse_blocks` / `render_blocks`; they keep working on top of the full
// renderer's palette and metrics until they migrate to `MarkdownView`.
//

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

        let (kind, text) = classify_prefix(trimmed);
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

/// The compatibility blocks as one selectable column of rich-text roots.
pub fn render_blocks(blocks: Vec<MarkdownBlock>) -> View {
    let palette = Palette { is_dark: true };
    let mut root = div()
        .id("console-markdown")
        .w_full()
        .min_w(0.)
        .flex()
        .flex_col()
        .gap(8.)
        .text_size(13.)
        .line_height(19.)
        .text_color(palette.text())
        .selectable(true);
    for (index, block) in blocks.into_iter().enumerate() {
        root = root.child(render_prefix_block(index, block, &palette));
    }
    root
}

fn render_prefix_block(index: usize, block: MarkdownBlock, palette: &Palette) -> View {
    let id = format!("md-text-{index}");
    match block.kind {
        MarkdownBlockKind::Paragraph => rich_text()
            .id(id)
            .w_full()
            .min_w(0.)
            .text_wrap(true)
            .child(text_span(block.text).text_color(palette.text()))
            .into(),
        MarkdownBlockKind::Heading { level } => {
            let (size, weight) = match level {
                1 => (19., 700),
                2 => (17., 700),
                3 => (15., 600),
                4..=6 => (13., 600),
                _ => (13., 600),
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
                        .text_color(palette.text()),
                )
                .into()
        }
        MarkdownBlockKind::Code { language } => {
            let mut shell = div()
                .id(format!("md-code-{index}"))
                .w_full()
                .min_w(0.)
                .rounded(6.)
                .border(1.)
                .border_color(palette.border())
                .bg(palette.inset())
                .overflow_hidden();
            if let Some(language) = language.filter(|language| !language.is_empty()) {
                shell = shell.child(
                    div()
                        .px(10.)
                        .pt(5.)
                        .selectable(false)
                        .text_size(10.)
                        .text_color(palette.tertiary())
                        .child(language.to_ascii_lowercase()),
                );
            }
            shell
                .child(
                    div().px(10.).py(6.).child(
                        rich_text()
                            .id(id)
                            .w_full()
                            .min_w(0.)
                            .text_wrap(false)
                            .font_family(FontFamily::Monospace)
                            .child(text_span(block.text).text_color(palette.secondary())),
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
                        .text_color(palette.tertiary())
                        .child(text_span(marker)),
                )
                .child(
                    rich_text()
                        .id(id)
                        .w_full()
                        .min_w(0.)
                        .text_wrap(true)
                        .child(text_span(block.text).text_color(palette.text())),
                )
                .into()
        }
        MarkdownBlockKind::Quote => row()
            .w_full()
            .min_w(0.)
            .gap(10.)
            .child(div().w(2.).shrink_0().rounded(2.).bg(palette.border()))
            .child(
                rich_text()
                    .id(id)
                    .w_full()
                    .min_w(0.)
                    .text_wrap(true)
                    .italic(true)
                    .child(text_span(block.text).text_color(palette.secondary())),
            )
            .into(),
    }
}

fn classify_prefix(line: &str) -> (MarkdownBlockKind, &str) {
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
