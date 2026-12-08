use super::*;

/// Icon size for the inline file-mention chip.
pub const FILE_MENTION_ICON_SIZE: f32 = 11.0;

/// Corner radius for the file-mention pill.
pub const FILE_MENTION_RADIUS: f32 = 4.0;

/// Background, border, and label colors for the file-mention pill: an
/// accent-tinted wash with an accent label. The GPUI version returned the
/// theme colors; here the wash/border carry alpha baked in.
pub fn file_mention_colors() -> (Color, Color, Color) {
    (
        tint_rgb(rgb(0x3B82F6), 0.10),
        tint_rgb(rgb(0x3B82F6), 0.28),
        rgb(0x3B82F6),
    )
}

/// Centralised inline file pill: file-type icon + filename label.
pub fn file_mention_chip(path: &str, label: impl Into<String>) -> View {
    let (bg, border, text_color) = file_mention_colors();
    row()
        .min_w(0.)
        .items_center()
        .gap(4.)
        .px(6.)
        .py(1.)
        .rounded(FILE_MENTION_RADIUS)
        .border(1.)
        .border_color(border)
        .bg(bg)
        .child(app_icon(file_icon_for(path), FILE_MENTION_ICON_SIZE))
        .child(
            text(label.into())
                .min_w(0.)
                .truncate()
                .text_size(12.5)
                .text_color(text_color),
        )
}

/// The icon a mention chip paints: a file-type icon for files, one generic
/// icon for skills and chats. The GPUI version resolved tinted per-type icons;
/// the shared `app_icon` set has no file-type glyphs, so folders, chats and
/// skills use their named icons and other files use the generic file glyph.
pub fn file_icon_for(path: &str) -> IconName {
    if path.ends_with('/') || path.ends_with('\\') {
        IconName::Folder
    } else {
        IconName::File
    }
}

/// A file mention range in a flat string. The range covers only the visible
/// filename; the surrounding whitespace remains part of the normal text flow.
#[derive(Clone, Debug)]
pub struct InlineFileMention {
    pub range: std::ops::Range<usize>,
    pub path: String,
}

/// One wrapped text with file mentions painted inline. The GPUI original was
/// a custom `Element` that painted chip washes from text-layout geometry so
/// the text could wrap around them; zgx has no per-run custom painting, so
/// this renders the text and each chip as flex items (a wrap before a chip is
/// approximated by the text nodes' own wrapping).
pub fn inline_file_mention_text(raw: impl Into<String>, mentions: Vec<InlineFileMention>) -> View {
    let content = raw.into();
    let mut sorted = mentions;
    sorted.sort_by_key(|m| m.range.start);
    let mut pieces: Vec<View> = Vec::new();
    let mut last = 0usize;
    for mention in sorted {
        if mention.range.start < last
            || mention.range.end > content.len()
            || mention.range.start >= mention.range.end
            || !content.is_char_boundary(mention.range.start)
            || !content.is_char_boundary(mention.range.end)
        {
            continue;
        }
        if mention.range.start > last {
            pieces.push(text(content[last..mention.range.start].to_string()).min_w(0.));
        }
        // Chat chips show just the slug; the `$` stays in the text sent.
        let shown_start =
            mention.range.start + usize::from(content.as_bytes()[mention.range.start] == b'$');
        pieces.push(file_mention_chip(
            &mention.path,
            content[shown_start..mention.range.end].to_string(),
        ));
        last = mention.range.end;
    }
    if last < content.len() {
        pieces.push(text(content[last..].to_string()).min_w(0.));
    }
    row().min_w(0.).grow().items_center().children(pieces)
}
