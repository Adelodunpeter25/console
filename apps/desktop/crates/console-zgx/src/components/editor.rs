use std::{ops::Range, path::Path};

use zgx::{compose::prelude::*, scene::Color, text::TextValue, theme::token};

const IN_BLOCK_COMMENT: u32 = 1;

const fn github_color(red: u8, green: u8, blue: u8) -> Color {
    Color(red, green, blue, 0xFF)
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

fn capture_at(spans: &[(Range<usize>, syntax::Capture)], byte: usize) -> Option<syntax::Capture> {
    spans
        .iter()
        .find(|(range, _)| range.contains(&byte))
        .map(|(_, capture)| *capture)
}

fn highlight_with_language(
    line: &str,
    state: u32,
    language: &syntax::Language,
) -> (Vec<(Range<usize>, Color)>, u32) {
    let char_bytes = (!line.is_ascii()).then(|| {
        let mut offsets: Vec<usize> = line.char_indices().map(|(byte, _)| byte).collect();
        offsets.push(line.len());
        offsets
    });
    let to_byte = |char_offset: usize| -> usize {
        match &char_bytes {
            Some(offsets) => offsets.get(char_offset).copied().unwrap_or(line.len()),
            None => char_offset.min(line.len()),
        }
    };

    let spans: Vec<(Range<usize>, syntax::Capture)> = syntax::highlight_themed(
        line,
        Some(language),
        0,
        Some(syntax::ThemePreset::GitHubDark),
    )
    .spans
    .into_iter()
    .filter_map(|span| {
        let start = to_byte(span.start);
        let end = to_byte(span.end);
        (start < end).then_some((start..end, span.capture))
    })
    .collect();

    let mut colors = Vec::new();
    let mut cursor = 0;
    if state & IN_BLOCK_COMMENT != 0 {
        match line.find("*/") {
            Some(close) => {
                cursor = close + 2;
                colors.push((0..cursor, capture_color(syntax::Capture::Comment)));
            }
            None => {
                colors.push((0..line.len(), capture_color(syntax::Capture::Comment)));
                return (colors, state | IN_BLOCK_COMMENT);
            }
        }
    }

    for (range, capture) in &spans {
        if range.end <= cursor {
            continue;
        }
        let start = range.start.max(cursor);
        let end = range.end.min(line.len());
        if start < end {
            colors.push((start..end, capture_color(*capture)));
        }
    }

    let comment = capture_color(syntax::Capture::Comment);
    let mut in_block = false;
    let mut opened_at = None;
    let bytes = line.as_bytes();
    let mut index = cursor;
    while index + 1 < bytes.len() {
        let pair = &bytes[index..index + 2];
        if in_block {
            if pair == b"*/" {
                in_block = false;
                opened_at = None;
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        if capture_at(&spans, index) == Some(syntax::Capture::String) {
            index += 1;
            continue;
        }
        if pair == b"//" {
            break;
        }
        if pair == b"/*" {
            in_block = true;
            opened_at = Some(index);
            index += 2;
            continue;
        }
        index += 1;
    }

    if let Some(open) = opened_at.filter(|_| in_block) {
        let mut trimmed = Vec::with_capacity(colors.len() + 1);
        for (range, color) in colors {
            if range.end <= open {
                trimmed.push((range, color));
            } else if range.start < open {
                trimmed.push((range.start..open, color));
            }
        }
        trimmed.push((open..line.len(), comment));
        colors = trimmed;
    }

    let next_state = if in_block {
        state | IN_BLOCK_COMMENT
    } else {
        state & !IN_BLOCK_COMMENT
    };
    (colors, next_state)
}

/// Colour one source line, carrying an unterminated `/* ... */` comment over
/// to the next line. Spans are byte offsets into `line`.
pub fn highlight_line(line: &str, state: u32) -> (Vec<(Range<usize>, Color)>, u32) {
    highlight_with_language(line, state, &syntax::RUST)
}

fn path_header(path: &str) -> View {
    let (dir, name) = match path.rfind('/') {
        Some(index) => (&path[..=index], &path[index + 1..]),
        None => ("", path),
    };
    row()
        .h(30.)
        .w_full()
        .shrink_0()
        .px(12.)
        .gap(6.)
        .items_center()
        .bg(token("console.canvas"))
        .child(
            text(dir.to_owned())
                .text_size(11.)
                .text_color(token("console.text_tertiary")),
        )
        .child(
            text(name.to_owned())
                .text_size(12.)
                .text_color(token("console.text")),
        )
}

/// A syntax-coloured, scrollable file view with a path header.
pub fn file_viewer(path: &str, text: String, read_only: bool) -> View {
    let header = path_header(path);
    let language =
        syntax::LanguageRegistry::for_path(Path::new(path)).unwrap_or(&syntax::PLAIN_TEXT);
    let label = format!("File: {path}");

    component(move |cx| {
        let value = cx.state(TextValue::from(text));
        let editor = text_area_value(label, value)
            .line_numbers(true)
            .read_only(read_only)
            .highlighter(move |line, state| highlight_with_language(line, state, language))
            .font_family(FontFamily::Monospace)
            .text_size(12.)
            .line_height(20.)
            .text_color(token("console.text"))
            .bg(token("console.chat"))
            .min_h(0.);

        column()
            .w_full()
            .h_full()
            .min_h(0.)
            .overflow_hidden()
            .bg(token("console.chat"))
            .child(header)
            .child(editor.grow())
    })
}
