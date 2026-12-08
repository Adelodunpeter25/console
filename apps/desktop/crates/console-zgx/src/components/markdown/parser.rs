//! Block and inline markdown parsing, ported from the GPUI `parser.rs`.
//!
//! pulldown-cmark is not a dependency of this crate, so the grammar the GPUI
//! parser got from it is hand-rolled here over the same constructs.
//!
//! A full parse produces a [`BlockTree`]: top-level blocks paired with their
//! byte ranges in the source. The range start of the last top-level block is a
//! *stable boundary* — appending to the source cannot change anything before
//! it — which is what [`IncrementalParser`] exploits so a streamed delta costs
//! roughly O(delta + last block) instead of O(document).

use std::ops::Range;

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
            b'$' if rest.starts_with("$$") => match rest[2..].find("$$") {
                Some(close) => {
                    push_plain(&mut plain, pieces, style);
                    pieces.push(InlinePiece::DisplayMath(rest[2..2 + close].to_owned()));
                    index += 2 + close + 2;
                }
                None => {
                    plain.push_str("$$");
                    index += 2;
                }
            },
            b'$' if inline_math_opens(rest) => match rest[1..].find('$') {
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
            },
            b'!' if rest.starts_with("![") => match image_target(rest) {
                Some((label, url, consumed)) => {
                    push_plain(&mut plain, pieces, style);
                    pieces.push(InlinePiece::Image { url, alt: label });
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
                    .filter(|&close| {
                        close > 0 && emphasis_closes(&rest[marker + close + marker..])
                    });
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
    for (start, end) in bare_url_spans(&text, "http://")
        .into_iter()
        .chain(bare_url_spans(&text, "https://"))
    {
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
            || text[..start].chars().next_back().is_some_and(|prev| {
                prev.is_whitespace() || prev.is_ascii_punctuation() || prev == '<'
            });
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
        if hashes > 0 && hashes <= 6 && trimmed[hashes..].starts_with(' ') {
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
                let content = stripped[1..]
                    .strip_prefix(' ')
                    .unwrap_or(stripped[1..].trim_start());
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

pub(super) fn push_line(target: &mut String, line: &str) {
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
        && bytes.iter().all(|&b| b == bytes[0] || b == b' ')
}

/// A list item marker: `Some((ordered_start, marker_width))`, where
/// `marker_width` is the columns of indent its continuation lines carry.
fn list_item_start(trimmed: &str) -> Option<(Option<u64>, usize)> {
    let bytes = trimmed.as_bytes();
    if matches!(bytes.first(), Some(b'-') | Some(b'*') | Some(b'+')) && bytes.get(1) == Some(&b' ')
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
            if indent >= item_marker_width && list_item_start(trimmed.trim_start()).is_none() {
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
    !line.contains([
        'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r',
        's', 't', 'u', 'v', 'w', 'x', 'y', 'z', 'A', 'Z',
    ]) && inner.split('|').all(|cell| {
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
            fence = if fence.is_some() {
                None
            } else {
                Some(leaked_marker(&marker))
            };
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
