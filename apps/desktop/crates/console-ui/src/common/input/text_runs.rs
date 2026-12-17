use std::collections::HashMap;
use std::ops::Range;

use gpui::{Hsla, TextRun, UnderlineStyle, px};

use super::mentions::ComposerMention;

/// Search-match rendering configuration passed into [`input_text_runs`].
///
/// Matches paint underneath the selection wash. Inactive matches get
/// `match_color`, and the one navigation is on gets `active_color`, which also
/// wins over the selection wash so the current match keeps its identity while
/// selected — the way a find widget conventionally paints it.
pub struct SearchPaint<'a> {
    pub matches: &'a [Range<usize>],
    pub active: Option<&'a Range<usize>>,
    pub match_color: Hsla,
    pub active_color: Hsla,
}

impl SearchPaint<'static> {
    pub fn none() -> Self {
        Self {
            matches: &[],
            active: None,
            match_color: gpui::transparent_black(),
            active_color: gpui::transparent_black(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn input_text_runs(
    text: &str,
    base_run: TextRun,
    selected_range: Option<&Range<usize>>,
    marked_range: Option<&Range<usize>>,
    _selection_color: Hsla,
    highlight: &[(Range<usize>, syntax::Capture)],
    token_color: impl Fn(syntax::Capture) -> Hsla,
    search: SearchPaint,
    mentions: &[ComposerMention],
    mention_color: Hsla,
    mention_bg_color: Hsla,
    // Per-path chip color overrides `(text, background)` for chips whose
    // upload is in flight or failed; everything else keeps the accent look.
    mention_styles: &HashMap<String, (Hsla, Hsla)>,
) -> Vec<TextRun> {
    let display_len = text.len();
    // Ranges can be stale after an edit and land inside a multi-byte char;
    // a run split there makes StyledText::with_runs panic.
    let snap = |offset: usize| {
        let mut offset = offset.min(display_len);
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    };
    let mut boundaries = vec![0, display_len];
    for range in [selected_range, marked_range].into_iter().flatten() {
        boundaries.push(snap(range.start));
        boundaries.push(snap(range.end));
    }
    for (range, _) in highlight {
        boundaries.push(snap(range.start));
        boundaries.push(snap(range.end));
    }
    for range in search.matches {
        boundaries.push(snap(range.start));
        boundaries.push(snap(range.end));
    }
    for mention in mentions {
        boundaries.push(snap(mention.range.start));
        boundaries.push(snap(mention.range.end));
        // Chat `$` and skill `/` prefixes are payload, not display: they get
        // their own run so the chip shows just the slug/name.
        if mention.is_chat() || mention.is_skill() || mention.is_model() {
            boundaries.push(snap(mention.range.start + 1));
        }
    }
    boundaries.sort_unstable();
    boundaries.dedup();

    // Token and match lists are sorted and non-overlapping, and every one of
    // their edges is a boundary, so each window has exactly one candidate —
    // found by binary search, keeping this linear-ish in the token count
    // rather than quadratic.
    let covering_match = |start: usize, end: usize| -> bool {
        let index = search.matches.partition_point(|range| range.end <= start);
        search
            .matches
            .get(index)
            .is_some_and(|range| range.start <= start && range.end >= end)
    };
    let covering_mention = |start: usize, end: usize| -> Option<&ComposerMention> {
        let index = mentions.partition_point(|m| m.range.end <= start);
        mentions
            .get(index)
            .filter(|m| m.range.start <= start && m.range.end >= end)
    };

    boundaries
        .windows(2)
        .filter_map(|boundary| {
            let start = boundary[0];
            let end = boundary[1];
            let token_index = highlight.partition_point(|(range, _)| range.end <= start);
            let covering = covering_mention(start, end);
            let is_in_mention = covering.is_some();
            let mention_style = covering
                .and_then(|m| mention_styles.get(&m.path))
                .copied();
            let is_selected =
                selected_range.is_some_and(|range| range.start < end && range.end > start);
            let hidden_prefix = is_in_mention
                && end == start + 1
                && mentions.iter().any(|m| {
                    m.range.start == start && (m.is_chat() || m.is_skill() || m.is_model())
                });
            let color = if is_selected {
                gpui::white()
            } else if hidden_prefix {
                // Fully transparent: any tint over the pill's own wash
                // composites to a visible ghost.
                gpui::transparent_black()
            } else if is_in_mention {
                mention_style.map_or(mention_color, |(text, _)| text)
            } else {
                highlight
                    .get(token_index)
                    .filter(|(range, _)| range.start <= start && range.end >= end)
                    .map_or(base_run.color, |(_, class)| token_color(*class))
            };
            let background_color = if search
                .active
                .is_some_and(|range| range.start <= start && range.end >= end)
            {
                Some(search.active_color)
            } else if covering_match(start, end) {
                Some(search.match_color)
            } else if is_in_mention {
                Some(mention_style.map_or(mention_bg_color, |(_, bg)| bg))
            } else {
                None
            };
            (start < end).then(|| TextRun {
                len: end - start,
                color,
                background_color,
                underline: marked_range
                    .filter(|range| range.start < end && range.end > start)
                    .map(|_| UnderlineStyle {
                        color: Some(base_run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                ..base_run.clone()
            })
        })
        .collect()
}
