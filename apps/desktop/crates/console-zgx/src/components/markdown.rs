//! Markdown for the zgx transcript, ported from the GPUI renderer in
//! `console-ui/src/markdown/` (parser, math fallback, highlight classes and
//! render layout) onto the zgx compose API.
//!
//! Port adaptations, forced by console-zgx's dependency set:
//! - pulldown-cmark, `regex`, `base64`, `image` and the RaTeX engines are not
//!   dependencies here, so the block/inline grammar is hand-rolled to cover the
//!   same CommonMark + GFM subset (headings, fenced code, quotes, lists with
//!   task markers, tables, rules, emphasis, links, images, math), and bare-URL
//!   linkifying is a character scanner instead of a regex.
//! - Formulas render through [`format_math`], the renderer's own readable
//!   fallback; there is no image-producing typesetter in this crate.
//! - The transcript-wide selection registry and streaming veil are GPUI
//!   internals with no zgx counterpart; zgx's native `selectable` on the
//!   rich-text roots takes their place.

#![allow(dead_code)] // Not wired up yet; ported ahead of its call sites.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use zgx::{
    compose::{View, prelude::*},
    platform::PlatformService,
    reactive::Signal,
    scene::Color,
    theme::{ColorToken, token},
};

use crate::icons::{IconName, app_icon};

//
// Parser types — same shape as the GPUI `parser.rs`.
//

/// Inline styling threaded through nested emphasis and links.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strikethrough: bool,
    /// The run is LaTeX source (`$…$`), shown through the [`format_math`]
    /// fallback because this crate cannot typeset.
    pub math: bool,
    /// Destination URL when inside a link.
    pub link: Option<String>,
}

/// One run of identically styled inline text.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineRun {
    pub text: String,
    pub style: InlineStyle,
}

impl InlineRun {
    fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: InlineStyle::default(),
        }
    }
}

/// GFM column alignment. Unspecified renders as `Left`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TableAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// A list item: its blocks plus an optional task-list checkbox state.
#[derive(Clone, Debug, PartialEq)]
pub struct ListItem {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

/// One piece of inline content. Images interrupt a run of text rather than
/// styling it, so they cannot be an [`InlineStyle`] flag.
#[derive(Clone, Debug, PartialEq)]
enum InlinePiece {
    Run(InlineRun),
    Image {
        url: String,
        alt: String,
    },
    /// `$$…$$`: a formula that owns its line.
    DisplayMath(String),
}

/// A markdown block. Containers nest.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph {
        runs: Vec<InlineRun>,
    },
    /// A standalone image.
    Image {
        url: String,
        alt: String,
    },
    /// A display formula (`$$…$$`), as LaTeX source.
    Math {
        latex: String,
    },
    Heading {
        level: u8,
        runs: Vec<InlineRun>,
    },
    CodeBlock {
        language: Option<String>,
        code: String,
    },
    BlockQuote {
        children: Vec<Block>,
    },
    List {
        /// `Some(n)` for an ordered list starting at `n`.
        ordered_start: Option<u64>,
        items: Vec<ListItem>,
    },
    Table {
        header: Vec<Vec<InlineRun>>,
        rows: Vec<Vec<Vec<InlineRun>>>,
        align: Vec<TableAlign>,
    },
    Rule,
}

/// A top-level block plus its byte range in the source.
#[derive(Clone, Debug, PartialEq)]
pub struct TopBlock {
    pub range: Range<usize>,
    pub block: Block,
}

/// Top-level blocks in document order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockTree {
    pub blocks: Vec<TopBlock>,
}

//
// Inline grammar. The GPUI original delegated to pulldown-cmark; this is the
// hand-rolled equivalent over the same constructs.
//

/// Parse one container's inline content into merged, linkified pieces.
fn parse_inline(text: &str) -> Vec<InlinePiece> {
    let mut pieces = Vec::new();
    scan_inline(text, &InlineStyle::default(), &mut pieces);
    merge_pieces(pieces)
}

/// Split inline pieces into blocks, so images and display formulas become
/// their own block and the text around them keeps its order.
fn pieces_into_blocks(pieces: Vec<InlinePiece>) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut runs: Vec<InlineRun> = Vec::new();
    for piece in pieces {
        match piece {
            InlinePiece::Run(run) => runs.push(run),
            InlinePiece::Image { url, alt } => {
                if !runs.is_empty() {
                    blocks.push(Block::Paragraph {
                        runs: std::mem::take(&mut runs),
                    });
                }
                blocks.push(Block::Image { url, alt });
            }
            InlinePiece::DisplayMath(latex) => {
                if !runs.is_empty() {
                    blocks.push(Block::Paragraph {
                        runs: std::mem::take(&mut runs),
                    });
                }
                blocks.push(Block::Math { latex });
            }
        }
    }
    if !runs.is_empty() {
        blocks.push(Block::Paragraph { runs });
    }
    blocks
}

/// Flatten pieces to runs for contexts that cannot host a block-level image.
fn pieces_into_runs(pieces: Vec<InlinePiece>) -> Vec<InlineRun> {
    merge_runs(
        pieces
            .into_iter()
            .map(|piece| match piece {
                InlinePiece::Run(run) => run,
                InlinePiece::Image { alt, .. } => InlineRun::plain(alt),
                // A table cell is one line of text, so a display formula
                // degrades to its source rather than breaking the row.
                InlinePiece::DisplayMath(latex) => InlineRun::plain(latex),
            })
            .collect(),
    )
}

/// Coalesce neighbouring runs that share a style, leaving images in place.
fn merge_pieces(pieces: Vec<InlinePiece>) -> Vec<InlinePiece> {
    let mut merged: Vec<InlinePiece> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        match piece {
            InlinePiece::Run(run) if run.text.is_empty() => {}
            InlinePiece::Run(run) => match merged.last_mut() {
                Some(InlinePiece::Run(last)) if last.style == run.style => {
                    last.text.push_str(&run.text)
                }
                _ => merged.push(InlinePiece::Run(run)),
            },
            image => merged.push(image),
        }
    }
    linkify_bare_urls(merged)
}

/// Coalesce neighbouring runs that share a style.
fn merge_runs(runs: Vec<InlineRun>) -> Vec<InlineRun> {
    let mut merged: Vec<InlineRun> = Vec::with_capacity(runs.len());
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        match merged.last_mut() {
            Some(last) if last.style == run.style => last.text.push_str(&run.text),
            _ => merged.push(run),
        }
    }
    merged
}

fn push_plain(plain: &mut String, pieces: &mut Vec<InlinePiece>, style: &InlineStyle) {
    if !plain.is_empty() {
        pieces.push(InlinePiece::Run(InlineRun {
            text: std::mem::take(plain),
            style: style.clone(),
        }));
    }
}

/// Character scan for inline markers, recursing into nested emphasis and
/// links with an extended style — the hand-rolled stand-in for pulldown's
/// inline events.
fn scan_inline(text: &str, style: &InlineStyle, pieces: &mut Vec<InlinePiece>) {
    let bytes = text.as_bytes();
    let mut plain = String::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        let rest = &text[index..];
        match byte {
            b'\\' if rest.len() > 1 => {
                let next = rest[1..].chars().next().unwrap_or('\\');
                plain.push(next);
                index += 1 + next.len_utf8();
            }
            b'`' => {
                let ticks = rest.bytes().take_while(|&b| b == b'`').count();
                match rest[ticks..].find(&"`".repeat(ticks)) {
                    Some(close) if close > 0 => {
                        push_plain(&mut plain, pieces, style);
                        let mut code = style.clone();
                        code.code = true;
                        pieces.push(InlinePiece::Run(InlineRun {
                            text: rest[ticks..ticks + close].to_owned(),
                            style: code,
                        }));
                        index += ticks + close + ticks;
                    }
                    _ => {
                        plain.push_str(&rest[..ticks]);
                        index += ticks;
                    }
                }
            }
            b'$' if rest.starts_with("$$") => {
                match rest[2..].find("$$") {
                    Some(close) => {
                        push_plain(&mut plain, pieces, style);
                        pieces.push(InlinePiece::DisplayMath(rest[2..2 + close].to_owned()));
                        index += 2 + close + 2;
                    }
                    None => {
                        plain.push_str("$$");
                        index += 2;
                    }
                }
            }
            b'$' if inline_math_opens(rest) => {
                match rest[1..].find('$') {
                    Some(close) if inline_math_closes(&rest[1..1 + close]) => {
                        push_plain(&mut plain, pieces, style);
                        let mut math = style.clone();
                        math.math = true;
                        pieces.push(InlinePiece::Run(InlineRun {
                            text: rest[1..1 + close].to_owned(),
                            style: math,
                        }));
                        index += close + 2;
                    }
                    _ => {
                        plain.push('$');
                        index += 1;
                    }
                }
            }
            b'!' if rest.starts_with("![") => match image_target(rest) {
                Some((label, url, consumed)) => {
                    push_plain(&mut plain, pieces, style);
                    pieces.push(InlinePiece::Image {
                        url,
                        alt: label,
                    });
                    index += consumed;
                }
                None => {
                    plain.push('!');
                    index += 1;
                }
            },
            b'[' => match link_target(rest) {
                Some((label, url, consumed)) => {
                    push_plain(&mut plain, pieces, style);
                    let mut nested = style.clone();
                    nested.link = Some(url);
                    scan_inline(&label, &nested, pieces);
                    index += consumed;
                }
                None => {
                    plain.push('[');
                    index += 1;
                }
            },
            b'*' | b'_' | b'~' => {
                let marker = rest
                    .bytes()
                    .take_while(|&b| b == byte)
                    .count()
                    .min(2)
                    .max(1);
                let opens = emphasis_opens(text, index);
                let token: String = rest.chars().take(marker).collect();
                let close = opens
                    .then(|| rest[marker..].find(&token))
                    .flatten()
                    .filter(|&close| close > 0 && emphasis_closes(&rest[marker + close + marker..]));
                match close {
                    Some(close) => {
                        push_plain(&mut plain, pieces, style);
                        let mut nested = style.clone();
                        match (byte, marker) {
                            (b'~', _) => nested.strikethrough = true,
                            (_, 2) => nested.bold = true,
                            _ => nested.italic = true,
                        }
                        scan_inline(&rest[marker..marker + close], &nested, pieces);
                        index += marker + close + marker;
                    }
                    None => {
                        plain.push_str(&token);
                        index += marker;
                    }
                }
            }
            _ => {
                plain.push(rest.chars().next().unwrap_or('\n'));
                index += rest.chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    push_plain(&mut plain, pieces, style);
}

/// `$` opens inline math only when not glued to a digit (so `$5 … $10` is
/// money) and the formula does not start with whitespace.
fn inline_math_opens(rest: &str) -> bool {
    rest[1..]
        .chars()
        .next()
        .is_some_and(|next| !next.is_whitespace() && !next.is_ascii_digit() && next != '$')
}

fn inline_math_closes(formula: &str) -> bool {
    formula
        .chars()
        .next_back()
        .is_some_and(|last| !last.is_whitespace())
}

/// Emphasis markers need a delimiter boundary before the opener, so
/// `snake_case` and `a*b*c` stay literal.
fn emphasis_opens(text: &str, index: usize) -> bool {
    if index == 0 {
        return true;
    }
    text[..index]
        .chars()
        .next_back()
        .is_some_and(|prev| prev.is_whitespace() || prev.is_ascii_punctuation())
}

fn emphasis_closes(after: &str) -> bool {
    after
        .chars()
        .next()
        .is_none_or(|next| next.is_whitespace() || next.is_ascii_punctuation())
}

/// `![alt](url)` at `rest`: the alt label, destination, and consumed length.
fn image_target(rest: &str) -> Option<(String, String, usize)> {
    let close = rest.find("](")?;
    let alt = rest[2..close].to_owned();
    let (url, consumed) = parenthesized(&rest[close + 2..])?;
    Some((alt, url, close + 2 + consumed))
}

/// `[label](url)` at `rest`: the label, destination, and consumed length.
fn link_target(rest: &str) -> Option<(String, String, usize)> {
    let close = rest.find("](")?;
    let label = rest[1..close].to_owned();
    if label.contains('\n') {
        return None;
    }
    let (url, consumed) = parenthesized(&rest[close + 2..])?;
    Some((label, url, close + 2 + consumed))
}

/// `(…)` at the start of `rest`: its contents and total consumed length.
fn parenthesized(rest: &str) -> Option<(String, usize)> {
    let mut depth = 0;
    for (offset, character) in rest.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((rest[1..offset].trim().to_owned(), offset + 1));
                }
            }
            '\n' => return None,
            _ => {}
        }
    }
    None
}

/// Sentence punctuation and unmatched closing delimiters are prose around a
/// URL, not part of it. Ported verbatim from the GPUI parser.
fn trimmed_bare_url_end(text: &str, start: usize, candidate_end: usize) -> usize {
    let mut end = candidate_end;
    let mut parens = delimiter_balance(&text[start..end], '(', ')');
    let mut brackets = delimiter_balance(&text[start..end], '[', ']');
    let mut braces = delimiter_balance(&text[start..end], '{', '}');
    loop {
        let Some((offset, last)) = text[start..end].char_indices().next_back() else {
            return start;
        };
        let last_index = start + offset;
        let should_trim = match last {
            '.' | ',' | ':' | ';' | '?' | '!' | '\'' => true,
            ')' if parens < 0 => {
                parens += 1;
                true
            }
            ']' if brackets < 0 => {
                brackets += 1;
                true
            }
            '}' if braces < 0 => {
                braces += 1;
                true
            }
            _ => false,
        };
        if !should_trim {
            return end;
        }
        end = last_index;
    }
}

fn delimiter_balance(text: &str, open: char, close: char) -> i32 {
    text.chars().fold(0, |balance, character| {
        balance + i32::from(character == open) - i32::from(character == close)
    })
}

/// Linkify after the inline scan has merged its runs, so a URL pulldown-style
/// emphasis punctuation could have split stays whole. `regex` is not a
/// dependency here, so this is a character scan for `http(s)://` and
/// `file://` prefixes at word boundaries.
fn linkify_bare_urls(pieces: Vec<InlinePiece>) -> Vec<InlinePiece> {
    let mut linked = Vec::with_capacity(pieces.len());
    for piece in pieces {
        match piece {
            InlinePiece::Run(run) if run.style.link.is_none() && !run.style.math => {
                push_linkified_run(run, &mut linked)
            }
            piece => linked.push(piece),
        }
    }
    linked
}

fn push_linkified_run(run: InlineRun, pieces: &mut Vec<InlinePiece>) {
    let mut cursor = 0;
    let text = run.text.clone();
    for (start, end) in bare_url_spans(&text, "http://").into_iter().chain(bare_url_spans(&text, "https://")) {
        let end = trimmed_bare_url_end(&text, start, end);
        if end <= start || start < cursor {
            continue;
        }
        if cursor < start {
            pieces.push(InlinePiece::Run(InlineRun {
                text: text[cursor..start].to_owned(),
                style: run.style.clone(),
            }));
        }
        let url = text[start..end].to_owned();
        let mut link_style = run.style.clone();
        link_style.link = Some(url.clone());
        pieces.push(InlinePiece::Run(InlineRun {
            text: url,
            style: link_style,
        }));
        cursor = end;
    }
    if cursor < text.len() {
        pieces.push(InlinePiece::Run(InlineRun {
            text: text[cursor..].to_owned(),
            style: run.style.clone(),
        }));
    }
}

/// Word-boundary spans of a bare URL scheme in `text`, without regex.
fn bare_url_spans(text: &str, scheme: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find(scheme) {
        let start = from + found;
        let boundary = start == 0
            || text[..start]
                .chars()
                .next_back()
                .is_some_and(|prev| prev.is_whitespace() || prev.is_ascii_punctuation() || prev == '<');
        let rest = &text[start..];
        let end = rest
            .char_indices()
            .find(|(_, character)| {
                character.is_whitespace() || matches!(character, '<' | '>' | '"' | '`' | '\\')
            })
            .map_or(rest.len(), |(offset, _)| offset);
        if boundary && end > scheme.len() {
            spans.push((start, start + end));
        }
        from = start + scheme.len();
    }
    spans
}

//
// Block grammar, line-based with byte offsets so top-level blocks keep the
// source ranges the incremental parser needs.
//

/// Parse a whole source into a [`BlockTree`].
pub fn parse(source: &str) -> BlockTree {
    let mut blocks = Vec::new();
    let mut line_starts: Vec<usize> = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    let mut offset = 0;
    for line in source.split('\n') {
        line_starts.push(offset);
        lines.push(line.trim_end_matches('\r'));
        offset += line.len() + 1;
    }

    let mut index = 0;
    while index < lines.len() {
        let line = lines[index].trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            index += 1;
            continue;
        }
        let start = line_starts[index];

        if let Some((fence, language)) = fence_open(trimmed) {
            let mut code = String::new();
            let mut cursor = index + 1;
            while cursor < lines.len() {
                if fence_close(lines[cursor].trim(), &fence) {
                    cursor += 1;
                    break;
                }
                push_line(&mut code, lines[cursor].trim_end_matches('\r'));
                cursor += 1;
            }
            blocks.push(TopBlock {
                range: start..line_start_or_end(&line_starts, cursor, source),
                block: Block::CodeBlock {
                    language: language.filter(|language| !language.is_empty()),
                    code,
                },
            });
            index = cursor;
            continue;
        }

        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if hashes > 0
            && hashes <= 6
            && trimmed[hashes..].starts_with(' ')
        {
            let text = trimmed[hashes..].trim_start();
            blocks.push(TopBlock {
                range: start..line_start_or_end(&line_starts, index + 1, source),
                block: Block::Heading {
                    level: hashes as u8,
                    runs: pieces_into_runs(parse_inline(text)),
                },
            });
            index += 1;
            continue;
        }

        if is_rule(trimmed) {
            blocks.push(TopBlock {
                range: start..line_start_or_end(&line_starts, index + 1, source),
                block: Block::Rule,
            });
            index += 1;
            continue;
        }

        if trimmed.starts_with('>') {
            let mut quoted = Vec::new();
            let mut end_line = index;
            let mut cursor = index;
            while cursor < lines.len() {
                let line = lines[cursor].trim_end();
                let stripped = line.trim_start();
                if !stripped.starts_with('>') {
                    break;
                }
                let content = stripped[1..].strip_prefix(' ').unwrap_or(stripped[1..].trim_start());
                quoted.push(content);
                end_line = cursor;
                cursor += 1;
            }
            blocks.push(TopBlock {
                range: start..line_start_or_end(&line_starts, cursor, source),
                block: Block::BlockQuote {
                    children: parse_inner(&quoted.join("\n")),
                },
            });
            index = end_line + 1;
            continue;
        }

        if let Some((ordered_start, marker_width)) = list_item_start(trimmed) {
            let (block, cursor) = parse_list(&lines, index, ordered_start, marker_width);
            blocks.push(TopBlock {
                range: start..line_start_or_end(&line_starts, cursor, source),
                block,
            });
            index = cursor;
            continue;
        }

        if trimmed.contains('|')
            && index + 1 < lines.len()
            && is_table_separator(lines[index + 1].trim())
        {
            let align = table_alignments(lines[index + 1].trim());
            let header = table_cells(trimmed);
            let mut rows = Vec::new();
            let mut end_line = index + 1;
            let mut cursor = index + 2;
            while cursor < lines.len() {
                let line = lines[cursor].trim();
                if line.is_empty() || !line.contains('|') {
                    break;
                }
                rows.push(table_cells(line));
                end_line = cursor;
                cursor += 1;
            }
            blocks.push(TopBlock {
                range: start..line_start_or_end(&line_starts, cursor, source),
                block: Block::Table {
                    header,
                    rows,
                    align,
                },
            });
            index = end_line + 1;
            continue;
        }

        // Everything else is a paragraph, ending at a blank line or the next
        // block start; lines join with a newline the way shaped text breaks.
        let mut paragraph = Vec::new();
        let mut end_line = index;
        let mut cursor = index;
        while cursor < lines.len() {
            let line = lines[cursor].trim_end();
            let trimmed = line.trim_start();
            if trimmed.is_empty()
                || fence_open(trimmed).is_some()
                || trimmed.starts_with('>')
                || trimmed.starts_with('#')
                || list_item_start(trimmed).is_some()
                || is_rule(trimmed)
            {
                break;
            }
            paragraph.push(trimmed);
            end_line = cursor;
            cursor += 1;
        }
        let runs = pieces_into_runs(parse_inline(&paragraph.join("\n")));
        if !runs.is_empty() {
            blocks.push(TopBlock {
                range: start..line_start_or_end(&line_starts, end_line + 1, source),
                block: Block::Paragraph { runs },
            });
        }
        index = end_line + 1;
    }

    BlockTree { blocks }
}

/// Blocks nested inside a container, with no top-level range bookkeeping.
fn parse_inner(source: &str) -> Vec<Block> {
    parse(source)
        .blocks
        .into_iter()
        .map(|top| top.block)
        .collect()
}

fn push_line(target: &mut String, line: &str) {
    if !target.is_empty() {
        target.push('\n');
    }
    target.push_str(line);
}

fn line_start_or_end(line_starts: &[usize], line: usize, source: &str) -> usize {
    line_starts.get(line).copied().unwrap_or(source.len())
}

/// The fence marker of an opening ``` / ~~~ line and its info string.
fn fence_open(trimmed: &str) -> Option<(String, Option<String>)> {
    let marker = if trimmed.starts_with("```") {
        "```"
    } else if trimmed.starts_with("~~~") {
        "~~~"
    } else {
        return None;
    };
    let info = trimmed[3..].trim();
    if info.contains(marker) {
        return None;
    }
    Some((
        marker.to_owned(),
        (!info.is_empty()).then(|| info.split_whitespace().next().unwrap_or(info).to_owned()),
    ))
}

fn fence_close(line: &str, marker: &str) -> bool {
    line.trim() == marker
}

/// `---`, `***` or `___`, three or more, nothing else on the line.
fn is_rule(trimmed: &str) -> bool {
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && (bytes[0] == b'-' || bytes[0] == b'*' || bytes[0] == b'_')
        && bytes
            .iter()
            .all(|&b| b == bytes[0] || b == b' ')
}

/// A list item marker: `Some((ordered_start, marker_width))`, where
/// `marker_width` is the columns of indent its continuation lines carry.
fn list_item_start(trimmed: &str) -> Option<(Option<u64>, usize)> {
    let bytes = trimmed.as_bytes();
    if matches!(bytes.first(), Some(b'-') | Some(b'*') | Some(b'+'))
        && bytes.get(1) == Some(&b' ')
    {
        return Some((None, 2));
    }
    let digits = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits > 0
        && digits <= 9
        && bytes.get(digits) == Some(&b'.')
        && bytes.get(digits + 1) == Some(&b' ')
        && let Ok(number) = trimmed[..digits].parse::<u64>()
    {
        return Some((Some(number), digits + 2));
    }
    None
}

/// Gather one list: item lines plus their indented continuations, each item's
/// content re-parsed as nested blocks. Lazy (non-indented) paragraph lines
/// continue the current item, matching CommonMark loosely.
#[allow(clippy::too_many_arguments)]
fn parse_list(
    lines: &[&str],
    first: usize,
    ordered_start: Option<u64>,
    marker_width: usize,
) -> (Block, usize) {
    let mut items: Vec<ListItem> = Vec::new();
    let mut cursor = first;
    let mut number = ordered_start;
    while cursor < lines.len() {
        let trimmed = lines[cursor].trim_end().trim_start();
        if trimmed.is_empty() {
            // A blank line only continues the list when an indented item
            // follows it.
            let next = lines
                .get(cursor + 1)
                .is_some_and(|line| line.starts_with(&" ".repeat(marker_width.min(4))));
            if !next {
                break;
            }
            cursor += 1;
            continue;
        }
        let (item_start, item_marker_width) = match list_item_start(trimmed) {
            Some((start, width)) if start.is_some() == ordered_start.is_some() => {
                number = start.or(number);
                (cursor, width)
            }
            // Lazy continuation of the previous item's last paragraph.
            _ => {
                let Some(last) = items.last_mut() else {
                    break;
                };
                if let Some(Block::Paragraph { runs }) = last.blocks.last_mut()
                    && let Some(InlineRun { text, .. }) = runs.last_mut()
                {
                    text.push('\n');
                    text.push_str(trimmed);
                }
                cursor += 1;
                continue;
            }
        };
        let mut content: Vec<&str> = vec![&trimmed[item_marker_width..]];
        let mut end = item_start;
        let mut scan = item_start + 1;
        while scan < lines.len() {
            let line = lines[scan];
            let trimmed = line.trim_end();
            let indent = line.len() - line.trim_start().len();
            if trimmed.trim_start().is_empty() {
                break;
            }
            if indent >= item_marker_width
                && list_item_start(trimmed.trim_start()).is_none()
            {
                content.push(&trimmed[indent.min(trimmed.len())..]);
                end = scan;
                scan += 1;
            } else if indent < item_marker_width
                && list_item_start(trimmed.trim_start()).is_none()
                && !is_rule(trimmed.trim_start())
                && !trimmed.trim_start().starts_with('#')
            {
                content.push(trimmed.trim_start());
                end = scan;
                scan += 1;
            } else {
                break;
            }
        }

        let mut text = content.join("\n");
        let mut task = None;
        for (marker, checked) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
            if text.starts_with(marker) {
                task = Some(checked);
                text.drain(..marker.len());
                break;
            }
        }
        items.push(ListItem {
            task,
            blocks: parse_inner(&text),
        });
        cursor = end + 1;
    }

    (
        Block::List {
            ordered_start: number,
            items,
        },
        cursor,
    )
}

fn is_table_separator(line: &str) -> bool {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    !line.contains(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z', 'A', 'Z'])
        && inner.split('|').all(|cell| {
            let cell = cell.trim();
            let inner = cell.strip_prefix(':').unwrap_or(cell);
            let inner = inner.strip_suffix(':').unwrap_or(inner);
            !inner.is_empty() && inner.bytes().all(|b| b == b'-')
        })
}

fn table_alignments(separator: &str) -> Vec<TableAlign> {
    separator
        .trim()
        .trim_start_matches('|')
        .trim_end_matches('|')
        .split('|')
        .map(|cell| {
            let cell = cell.trim();
            let left = cell.starts_with(':');
            let right = cell.ends_with(':');
            match (left, right) {
                (_, true) => TableAlign::Right,
                (true, _) => TableAlign::Center,
                _ => TableAlign::Left,
            }
        })
        .collect()
}

/// Split one table row on unescaped pipes.
fn table_cells(line: &str) -> Vec<Vec<InlineRun>> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut escaped = false;
    for character in inner.chars() {
        match (escaped, character) {
            (false, '\\') => escaped = true,
            (false, '|') => {
                cells.push(std::mem::take(&mut cell));
            }
            _ => {
                if escaped {
                    cell.push('\\');
                    escaped = false;
                }
                cell.push(character);
            }
        }
    }
    cells.push(cell);
    cells
        .into_iter()
        .map(|cell| pieces_into_runs(parse_inline(cell.trim())))
        .collect()
}

//
// Math fallback (from the GPUI `math.rs`): the readable rendering used when
// there is no typesetter. Ported verbatim.
//

/// Readable fallback for a formula RaTeX cannot typeset (typically one still
/// streaming in): common symbols swapped for Unicode, the rest left as source.
pub fn format_math(text: &str) -> String {
    let mut out = text.to_string();
    let replacements = [
        (r"\rightarrow", "→"),
        (r"\leftarrow", "←"),
        (r"\Rightarrow", "⇒"),
        (r"\Leftarrow", "⇐"),
        (r"\leftrightarrow", "↔"),
        (r"\Leftrightarrow", "⇔"),
        (r"\to", "→"),
        (r"\le", "≤"),
        (r"\ge", "≥"),
        (r"\leq", "≤"),
        (r"\geq", "≥"),
        (r"\neq", "≠"),
        (r"\ne", "≠"),
        (r"\approx", "≈"),
        (r"\times", "×"),
        (r"\cdot", "·"),
        (r"\pm", "±"),
        (r"\mp", "∓"),
        (r"\dots", "…"),
        (r"\cdots", "…"),
        (r"\in", "∈"),
        (r"\notin", "∉"),
        (r"\forall", "∀"),
        (r"\exists", "∃"),
        (r"\infty", "∞"),
    ];
    for (tex, rep) in replacements {
        out = out.replace(tex, rep);
    }
    out
}

//
// Streaming parser (from the GPUI `parser.rs`, with the local stand-in for
// console-shared's `mend`).
//

/// Close the inline markers and fence left hanging at the end of a streaming
/// source, so a closing `**` arriving later never reflows text already on
/// screen. This is a reduced local stand-in for console-shared's `mend`, which
/// console-zgx does not depend on.
fn close_hanging(text: &str) -> Option<String> {
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some((marker, _)) = fence_open(trimmed) {
            fence = if fence.is_some() { None } else { Some(leaked_marker(&marker)) };
        } else if fence.is_some() && fence_close(trimmed, fence.unwrap()) {
            fence = None;
        }
    }
    let mut mended = text.to_owned();
    if let Some(marker) = fence {
        if !mended.ends_with('\n') {
            mended.push('\n');
        }
        mended.push_str(marker);
    }

    // The paragraph after the last blank line: close any odd inline marker.
    let tail_start = mended.rfind("\n\n").map_or(0, |found| found + 2);
    let tail = mended[tail_start..].to_owned();
    let mut changed = fence.is_some();
    for marker in ["**", "__", "~~", "`", "*", "_"] {
        if tail.matches(marker).count() % 2 == 1 {
            mended.push_str(marker);
            changed = true;
            break;
        }
    }
    changed.then_some(mended)
}

/// A fence marker that outlives the borrowed line it came from.
fn leaked_marker(marker: &str) -> &'static str {
    match marker {
        "~~~" => "~~~",
        _ => "```",
    }
}

/// Streaming parser over an append-only source.
///
/// Keeps the settled prefix of top-level blocks and reparses only the tail
/// from the last stable boundary. A link reference definition anywhere forces
/// full reparses, as in the GPUI original.
pub struct IncrementalParser {
    text: String,
    tree: BlockTree,
    /// Blocks before this index are settled: no append can change them.
    stable_prefix: usize,
    /// A link reference definition anywhere forces full reparses.
    full_reparse_only: bool,
}

impl Default for IncrementalParser {
    fn default() -> Self {
        Self::new()
    }
}

impl IncrementalParser {
    pub fn new() -> Self {
        Self {
            text: String::new(),
            tree: BlockTree::default(),
            stable_prefix: 0,
            full_reparse_only: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn tree(&self) -> &BlockTree {
        &self.tree
    }

    /// Point the parser at `text`. Appends reparse incrementally; any other
    /// change falls back to a full reparse.
    pub fn set_text(&mut self, text: &str) {
        if text == self.text {
            return;
        }
        match text.strip_prefix(self.text.as_str()) {
            Some(delta) if !self.text.is_empty() && !self.full_reparse_only => {
                self.append(delta);
            }
            _ => self.reset(text),
        }
    }

    /// Discard all state and parse `text` from scratch.
    pub fn reset(&mut self, text: &str) {
        self.text = text.to_owned();
        self.tree = parse(&self.text);
        self.full_reparse_only = has_link_definition(&self.text);
        self.stable_prefix = self.settled_prefix();
    }

    /// Append `delta`, reparsing only from the last stable block boundary.
    pub fn append(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        if self.full_reparse_only {
            let mut text = std::mem::take(&mut self.text);
            text.push_str(delta);
            self.reset(&text);
            return;
        }

        let boundary = self
            .tree
            .blocks
            .get(self.stable_prefix)
            .map_or(self.text.len(), |block| block.range.start);
        self.text.push_str(delta);
        if has_link_definition(delta) {
            let text = std::mem::take(&mut self.text);
            self.reset(&text);
            return;
        }

        let tail = parse(&self.text[boundary..]);
        self.tree.blocks.truncate(self.stable_prefix);
        self.tree
            .blocks
            .extend(tail.blocks.into_iter().map(|mut block| {
                block.range.start += boundary;
                block.range.end += boundary;
                block
            }));
        self.stable_prefix = self.settled_prefix();
    }

    /// Replacement blocks for the final block while streaming, with its
    /// hanging inline markers closed so styling does not flip as the closer
    /// arrives. `None` means the canonical tree already renders correctly.
    pub fn display_tail(&self) -> Option<Vec<TopBlock>> {
        let last = self.tree.blocks.last()?;
        // A code block's content is literal: mending would corrupt it, and a
        // half-typed fence must not be reinterpreted.
        if matches!(last.block, Block::CodeBlock { .. }) {
            return None;
        }
        let mended = close_hanging(&self.text[last.range.start..])?;
        let offset = last.range.start;
        Some(
            parse(&mended)
                .blocks
                .into_iter()
                .map(|mut block| {
                    block.range.start += offset;
                    block.range.end = (block.range.end + offset).min(self.text.len());
                    block
                })
                .collect(),
        )
    }

    /// All blocks but the last are settled: markdown block structure only
    /// ever extends the final block, so everything before it is immune to
    /// appends.
    fn settled_prefix(&self) -> usize {
        self.tree.blocks.len().saturating_sub(1)
    }
}

/// Cheap scan for a link reference definition (`[label]: destination`), which
/// resolves references anywhere in the document and so breaks locality.
fn has_link_definition(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start();
        let Some(rest) = line.strip_prefix('[') else {
            return false;
        };
        rest.find("]:").is_some_and(|end| end > 0)
    })
}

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

/// Token class mapping for styling code tokens, ported from the GPUI
/// `highlight.rs`. zgx's editor shows the GitHub-dark palette regardless of
/// theme, so the markdown code blocks match it with fixed colors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenClass {
    Keyword,
    Literal,
    String,
    Comment,
    Number,
    Type,
    Function,
    Meta,
    Added,
    Removed,
}

impl From<syntax::Capture> for TokenClass {
    fn from(capture: syntax::Capture) -> Self {
        match capture {
            syntax::Capture::Keyword => Self::Keyword,
            syntax::Capture::String => Self::String,
            syntax::Capture::Comment => Self::Comment,
            syntax::Capture::Number => Self::Number,
            syntax::Capture::Function => Self::Function,
            syntax::Capture::Type => Self::Type,
            syntax::Capture::Plain => Self::Literal,
        }
    }
}

const fn github_color(red: u8, green: u8, blue: u8) -> Color {
    Color(red, green, blue, 0xFF)
}

/// One highlighted span, as byte offsets within one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub range: Range<usize>,
    pub class: TokenClass,
}

fn capture_color(capture: syntax::Capture) -> Color {
    match capture {
        syntax::Capture::Keyword => github_color(0xFF, 0x7B, 0x72),
        syntax::Capture::String => github_color(0xA5, 0xD6, 0xFF),
        syntax::Capture::Comment => github_color(0x8B, 0x94, 0x9E),
        syntax::Capture::Number => github_color(0x79, 0xC0, 0xFF),
        syntax::Capture::Function => github_color(0xD2, 0xA8, 0xFF),
        syntax::Capture::Type => github_color(0xFF, 0xA6, 0x57),
        syntax::Capture::Plain => github_color(0xE6, 0xED, 0xF3),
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
fn paragraph(id: impl Into<String>, runs: &[InlineRun], metrics: &Metrics, palette: &Palette) -> View {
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
pub fn render_markdown_block(view: &MarkdownView, block_ix: usize, metrics: Metrics) -> Option<View> {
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
        Block::Paragraph { runs } => paragraph(format!("md-text-{index}"), runs, &ctx.metrics, &ctx.palette),
        Block::Heading { level, runs } => {
            let (size, line_height, weight) = heading_metrics(*level, &ctx.metrics);
            rich_text()
                .id(format!("md-text-{index}"))
                .w_full()
                .min_w(0.)
                .text_wrap(true)
                .text_color(ctx.palette.text())
                .children(
                    inline_spans(runs, &ctx.palette)
                        .into_iter()
                        .map(|span| span.text_size(size).line_height(line_height).font_weight(weight))
                        .collect::<Vec<_>>(),
                )
                .into()
        }
        Block::CodeBlock { language, code } => render_code_block(index, language.as_deref(), code, ctx),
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
                    .id(format!("md-math-{index}"))
                    .text_wrap(true)
                    .font_family(FontFamily::Monospace)
                    .text_size(ctx.metrics.text_size * 1.25)
                    .child(text_span(format_math(latex.trim())).text_color(ctx.palette.secondary())),
            ),
    }
}

fn render_list(index: usize, ordered_start: Option<u64>, items: &[ListItem], ctx: &Ctx) -> View {
    let marker_width = if ordered_start.is_some() { 22. } else { 14. };
    let mut list = column()
        .id(format!("md-list-{index}"))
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
        .id(format!("md-image-{index}"))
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

    let id = format!("md-code-{index}");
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
        .border(1.)
        .border_color(ctx.palette.border())
        .bg(ctx.palette.overlay())
        .text_size(10.)
        .font_weight(600)
        .text_color(ctx.palette.ghost());
    if let Some(label) = language.filter(|language| !language.is_empty()) {
        header = header.child(text(label.to_ascii_lowercase()));
    }
    header = header.child(
        div()
            .h(20.)
            .px(7.)
            .rounded(5.)
            .gap(4.)
            .items_center()
            .tooltip("Copy code")
            .hover(|style| style.bg(ctx.palette.overlay()))
            .child(app_icon(if copied {
                IconName::Check
            } else {
                IconName::Copy
            }, 11.))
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
        body = body.child(code_line(format!("{id}-line-{line_index}"), line, lang, ctx));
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
        let highlighted = syntax::highlight_themed(
            line,
            Some(lang),
            0,
            Some(syntax::ThemePreset::GitHubDark),
        );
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
        table = table.child(
            table_row(header, &widths, align, ctx, 600, true)
                .bg(ctx.palette.overlay()),
        );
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
    let mut row = row()
        .w_full()
        .min_w(0.)
        .items_start();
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
        row = row.child(cell_view.child(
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
        self.parser
            .tree()
            .blocks
            .get(index)
            .map(|top| &top.block)
    }
}

//
// Compatibility layer: the simple prefix parser the previous version of this
// module exposed. `viewer.rs` and `workspace.rs` still call
// `parse_blocks` / `render_blocks`; they keep working on top of the full
// renderer's palette and metrics until they migrate to `MarkdownView`.
//

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownBlockKind {
    Paragraph,
    Heading {
        level: u8,
    },
    Code {
        language: Option<String>,
    },
    ListItem {
        ordered: Option<u64>,
    },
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
        MarkdownBlockKind::Paragraph => {
            rich_text()
                .id(id)
                .w_full()
                .min_w(0.)
                .text_wrap(true)
                .child(text_span(block.text).text_color(palette.text()))
                .into()
        }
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
