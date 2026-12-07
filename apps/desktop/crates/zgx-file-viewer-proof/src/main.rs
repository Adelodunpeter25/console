//! Smallest file-viewer proof for the zgx port (docs/plan/zgx-port.md §13):
//! open a file in `EditorHandle`, colour it with our syntax mapping, and jump
//! to line 100,000 of a generated document without laying out the whole file.
//!
//!   cargo run -p zgx-file-viewer-proof -- path/to/file.rs
//!   cargo run -p zgx-file-viewer-proof -- --jump-to 100000 --smoke-test

use std::{sync::Arc, time::Duration, time::Instant};

use zgx::{
    compose::{RowAlign, prelude::*},
    scene::Color,
    text::TextValue,
    text_layout::FontFamily,
};
use zgx_desktop::{Application, FontData, WindowOptions};

type LineColors = Vec<(std::ops::Range<usize>, Color)>;

#[derive(Clone, Copy)]
enum HighlighterKind {
    /// The real adapter: `syntax` captures mapped as in `markdown/highlight.rs`.
    Syntax(&'static syntax::Language),
    /// zgx replays state from line 0 on a deep jump; tree-sitter per line made
    /// the 100k jump take 23 s, so that document uses this cheap pure scanner.
    FastRust,
}

/// Mirrors `markdown/highlight.rs` and the dark palette in `markdown/render.rs`.
fn token_color(capture: syntax::Capture) -> Color {
    match capture {
        syntax::Capture::Keyword => Color(0xC9, 0x8B, 0xC0, 255),
        syntax::Capture::String => Color(0x94, 0xC0, 0x8A, 255),
        syntax::Capture::Comment => Color(0x6E, 0x76, 0x81, 255),
        syntax::Capture::Number => Color(0xD9, 0xA0, 0x5B, 255),
        syntax::Capture::Function | syntax::Capture::Type => Color(0x8F, 0xB8, 0xD9, 255),
        syntax::Capture::Plain => Color(0xC9, 0xD1, 0xD9, 255),
    }
}

/// `syntax` returns character offsets; zgx expects byte offsets into the line.
fn highlight_syntax(
    line: &str,
    language: &'static syntax::Language,
    colors: &mut LineColors,
    base: usize,
) {
    let spans = syntax::highlight_themed(line, Some(language), 0, None).spans;
    let bytes: Vec<usize> = line
        .char_indices()
        .map(|(at, _)| at)
        .chain([line.len()])
        .collect();
    for span in spans {
        let Some(&start) = bytes.get(span.start) else {
            continue;
        };
        let end = bytes.get(span.end).copied().unwrap_or(line.len());
        if start < end {
            colors.push((base + start..base + end, token_color(span.capture)));
        }
    }
}

fn highlight_fast_rust(line: &str, colors: &mut LineColors, base: usize) {
    use syntax::Capture;

    const KEYWORDS: &[&str] = &[
        "as", "const", "else", "enum", "fn", "for", "if", "impl", "in", "let", "mod", "mut", "pub",
        "return", "static", "struct", "trait", "type", "use", "where",
    ];
    const TYPES: &[&str] = &[
        "bool", "i32", "i64", "Option", "Result", "String", "u32", "u64", "usize",
    ];

    let bytes = line.as_bytes();
    let mut at = 0;
    let mut previous = "";
    while at < bytes.len() {
        let start = at;
        match bytes[at] {
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                colors.push((base + at..base + line.len(), token_color(Capture::Comment)));
                break;
            }
            b'"' => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += 1;
                }
                at = (at + 1).min(bytes.len());
                colors.push((base + start..base + at, token_color(Capture::String)));
            }
            byte if byte.is_ascii_alphabetic() || byte == b'_' => {
                while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                    at += 1;
                }
                let word = &line[start..at];
                let capture = if KEYWORDS.contains(&word) {
                    Capture::Keyword
                } else if TYPES.contains(&word) {
                    Capture::Type
                } else if previous == "fn" {
                    Capture::Function
                } else {
                    Capture::Plain
                };
                if capture != Capture::Plain {
                    colors.push((base + start..base + at, token_color(capture)));
                }
                previous = word;
            }
            byte if byte.is_ascii_digit() => {
                while at < bytes.len() && bytes[at].is_ascii_digit() {
                    at += 1;
                }
                colors.push((base + start..base + at, token_color(Capture::Number)));
                previous = "";
            }
            byte if byte.is_ascii_whitespace() => at += 1,
            _ => {
                at += 1;
                previous = "";
            }
        }
    }
}

/// The `u32` carry records an open `/* … */` comment. The callback is pure:
/// its answer depends only on the line text and that state, as zgx requires.
fn highlight_line(line: &str, state: u32, kind: HighlighterKind) -> (LineColors, u32) {
    use syntax::Capture;

    let mut colors = LineColors::new();
    let comment = token_color(Capture::Comment);
    let paint = |text: &str, colors: &mut LineColors, base: usize| match kind {
        HighlighterKind::Syntax(language) => highlight_syntax(text, language, colors, base),
        HighlighterKind::FastRust => highlight_fast_rust(text, colors, base),
    };

    if state != 0 {
        match line.find("*/") {
            Some(close) => {
                let end = close + 2;
                colors.push((0..end, comment));
                paint(&line[end..], &mut colors, end);
                (colors, 0)
            }
            None => {
                colors.push((0..line.len(), comment));
                (colors, state)
            }
        }
    } else if let Some(open) = line.find("/*") {
        let after_open = &line[open + 2..];
        if after_open.contains("*/") {
            paint(line, &mut colors, 0);
            (colors, 0)
        } else {
            paint(&line[..open], &mut colors, 0);
            colors.push((open..line.len(), comment));
            (colors, 1)
        }
    } else {
        paint(line, &mut colors, 0);
        (colors, 0)
    }
}

fn language_for(path: Option<&str>) -> &'static syntax::Language {
    path.and_then(|path| syntax::LanguageRegistry::for_path(std::path::Path::new(path)))
        .unwrap_or(&syntax::RUST)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut path = None;
    let mut jump = None;
    let mut smoke = false;
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--smoke-test" => smoke = true,
            "--jump-to" => {
                if let Some(value) = args.get(at + 1) {
                    jump = value.parse::<usize>().ok();
                    at += 1;
                }
            }
            arg if !arg.starts_with("--") => path = Some(arg.to_string()),
            _ => {}
        }
        at += 1;
    }

    let label = path
        .clone()
        .unwrap_or_else(|| "100,000 generated lines".to_string());
    let document = match &path {
        Some(path) => std::fs::read_to_string(path)?,
        None => (0..100_000)
            .map(|line| format!("fn line_{line}() -> usize {{ {line} }} // generated line {line}"))
            .collect::<Vec<_>>()
            .join("\n"),
    };
    let lines = document.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let highlighter = match path.as_deref() {
        Some(path) => HighlighterKind::Syntax(language_for(Some(path))),
        None => HighlighterKind::FastRust,
    };
    let target = jump.map(|one_based| one_based.saturating_sub(1));

    let mut app = Application::new();
    for bytes in [
        &include_bytes!("../../../assets/fonts/Geist.ttf")[..],
        &include_bytes!("../../../assets/fonts/Geist-Medium.ttf")[..],
        &include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf")[..],
    ] {
        app = app.font(FontData::new(Arc::<[u8]>::from(bytes))?);
    }

    app.window(WindowOptions {
        title: "Console — zgx file viewer proof".into(),
        width: 1120.,
        height: 760.,
        ..Default::default()
    })
    .run(move |cx| {
        let started = Instant::now();
        let top_line = cx.ui.signal(1usize);
        let header_top = top_line.clone();
        let report_top = top_line.clone();
        let value = cx.ui.signal(TextValue::from(document.clone()));
        let viewport = cx.viewport.clone();

        cx.render(
            column()
                .w_full()
                .h_full()
                .p(20.)
                .gap(10.)
                .bg(Color(0x0E, 0x10, 0x13, 255))
                .text_color(Color(0xC9, 0xD1, 0xD9, 255))
                .text_size(13.)
                .line_height(20.)
                .child(text(format!(
                    "EditorHandle proof · {label} · {lines} lines · {} bytes",
                    document.len()
                )))
                .child(text_signal(move || {
                    format!("first visible line: {}", header_top.get())
                }))
                .child(
                    text_area_value("File", value.clone())
                        .id("file")
                        .font_family(FontFamily::Monospace)
                        .text_wrap(false)
                        .read_only(true)
                        .line_numbers(true)
                        .highlighter(move |line, state| highlight_line(line, state, highlighter))
                        .on_top_line(move |line| {
                            top_line.set(line);
                        })
                        .reactive_style(move || {
                            Styles::new()
                                .w((viewport.get().0 - 40.).max(100.))
                                .h((viewport.get().1 - 92.).max(80.))
                        })
                        .on_mount(move |field| {
                            field.focus();
                            let Some(editor) = field.editor() else { return };
                            match target {
                                Some(line) => editor.scroll_to_line(line, RowAlign::Start),
                                None => editor.set_selection(0, 0),
                            }
                        }),
                ),
        );

        let open_ms = started.elapsed().as_secs_f64() * 1000.;
        if smoke {
            let window = cx.window.clone();
            let report_label = label.clone();
            cx.tasks.spawn(async move {
                for _ in 0..10 {
                    println!(
                        "PROOF file={report_label:?} lines={lines} first_visible={} open_ms={open_ms:.1}",
                        report_top.get()
                    );
                    zgx::timer::sleep(Duration::from_millis(100)).await;
                }
                window.close();
            });
        } else {
            println!("PROOF file={label:?} lines={lines} open_ms={open_ms:.1}");
        }
    })?;

    Ok(())
}
