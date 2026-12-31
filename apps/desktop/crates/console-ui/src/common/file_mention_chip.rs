use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, BorderStyle, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, LayoutId, ParentElement, Styled, StyledText, TextRun, TextStyleRefinement,
    UnderlineStyle, WhiteSpace, Window, div, point, px, quad,
};

use crate::markdown::file_links::has_valid_web_host;
use crate::markdown::parser::{BARE_WEB_URL, trimmed_bare_url_end};
use crate::markdown::render::{LinkHandler, Palette, TranscriptSelection, range_rects};
use crate::markdown::selection::{RegisteredText, TextKey};
use crate::theme::Theme;

/// Icon size for the inline file-mention chip. Shared by the composer paint
/// (`input/element.rs`) and the static bubble (`chat/message_bubble.rs`) so
/// the two stay visually identical.
pub const FILE_MENTION_ICON_SIZE: f32 = 11.0;

/// Downward nudge for the chip icon. Centering on the line box leaves the icon
/// visually high against lowercase text, whose x-height sits below that centre.
pub const FILE_MENTION_ICON_Y_NUDGE: f32 = 1.0;

/// Corner radius for the file-mention pill. Matches the composer's painted quad.
pub const FILE_MENTION_RADIUS: f32 = 4.0;

/// Background, border, and label colors for the file-mention pill.
/// This is the composer look: accent-tinted wash with an accent label.
pub fn file_mention_colors(theme: Theme) -> (Hsla, Hsla, Hsla) {
    (
        theme.accent.opacity(0.10),
        theme.accent.opacity(0.28),
        theme.accent,
    )
}

/// Centralised inline file pill: file-type icon + filename label.
///
/// The composer cannot embed a `div` inside its `StyledText`, so it paints the
/// same colors/metrics via
/// [`file_mention_colors`], [`FILE_MENTION_ICON_SIZE`], and
/// [`FILE_MENTION_RADIUS`] instead.
pub fn file_mention_chip(path: &str, label: impl Into<String>, theme: Theme) -> impl IntoElement {
    let (bg, border, text) = file_mention_colors(theme);
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(6.0))
        .py(px(1.0))
        .rounded(px(FILE_MENTION_RADIUS))
        .border_1()
        .border_color(border)
        .bg(bg)
        .child(crate::primitives::file_type_icon(
            path,
            FILE_MENTION_ICON_SIZE,
        ))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .text_color(text)
                .child(label.into()),
        )
}

/// The icon a mention chip paints: a file-type icon for files, one generic
/// icon for skills.
pub(crate) fn mention_icon(path: &str, size: f32, theme: Theme) -> gpui::AnyElement {
    if let Some(rest) = path.strip_prefix(console_shared::composer::mentions::MODEL_PATH_PREFIX) {
        let provider = rest.split_once(':').map_or("", |(provider, _)| provider);
        if provider.is_empty() {
            crate::primitives::app_icon(crate::primitives::IconName::Sparkle, size, theme.accent)
                .into_any_element()
        } else if let Some(icon) = crate::primitives::provider_color_icon(provider, size) {
            icon.into_any_element()
        } else {
            crate::primitives::provider_app_icon(
                provider,
                size,
                crate::primitives::provider_color(&theme, provider),
            )
            .into_any_element()
        }
    } else if path.starts_with(console_shared::composer::mentions::CHAT_PATH_PREFIX) {
        crate::primitives::app_icon(
            crate::primitives::IconName::ChatRoundLine,
            size,
            theme.accent,
        )
        .into_any_element()
    } else if path.starts_with(console_shared::composer::mentions::SKILL_PATH_PREFIX) {
        crate::primitives::app_icon(crate::primitives::IconName::Sparkle, size, theme.accent)
            .into_any_element()
    } else if path.starts_with(console_shared::composer::mentions::IMAGE_PATH_PREFIX) {
        crate::primitives::file_type_icon("image.png", size).into_any_element()
    } else if path.ends_with('/') || path.ends_with('\\') || std::path::Path::new(path).is_dir() {
        crate::primitives::app_icon(crate::primitives::IconName::Folder, size, theme.accent)
            .into_any_element()
    } else {
        crate::primitives::file_type_icon(path, size).into_any_element()
    }
}

/// Non-breaking space prefix reserved before filename to house the file icon and padding.
/// Because `\u{00A0}` is a Unicode glue character, it wraps with the filename to new rows
/// without ever collapsing or protruding into negative coordinates.
pub const FILE_MENTION_SPACER: &str = "\u{00A0}\u{00A0}\u{00A0}\u{00A0}";

/// Right padding inside the pill, as text so the chip's own wash stops short of
/// the following space and a visible gap is left before the next word.
pub const FILE_MENTION_TRAIL: &str = "\u{00A0}";

/// A file mention range in a flat string. The range covers only the visible
/// filename; the surrounding whitespace remains part of the normal text flow.
#[derive(Clone, Debug)]
pub(crate) struct InlineFileMention {
    pub range: Range<usize>,
    pub path: String,
}

struct MentionIconLayout {
    /// Set for an `[Image N]` chip, so a click can open that image.
    image_number: Option<usize>,
    path: String,
    spacer_range: Range<usize>,
    chip_range: Range<usize>,
    icon: gpui::AnyElement,
    layout_id: LayoutId,
}

pub(crate) struct InlineFileMentionLayout {
    text: StyledText,
    text_layout_state: (),
    mention_icons: Vec<MentionIconLayout>,
    /// The display text actually shaped (spacers included), for the
    /// selection registry's copy snapshot.
    flat_text: String,
    selection: Option<(TranscriptSelection, TextKey)>,
    links: Vec<(Range<usize>, String)>,
}

/// One wrapped text layout with file mentions painted inline.
///
/// A flex container cannot wrap a text child around sibling chips: each child
/// is an indivisible flex item. This element keeps the message as one
/// `StyledText` so the text shaper can wrap before and after every mention,
/// while the mention wash and icon are painted from that layout's geometry.
pub(crate) struct InlineFileMentionText {
    text: String,
    mentions: Vec<InlineFileMention>,
    /// Participation in the transcript's cross-element text selection: the
    /// shared selection state plus this element's registry key. `None` for
    /// surfaces without selection (the composer's own field).
    selection: Option<(TranscriptSelection, TextKey)>,
    /// Opens the picture behind an `[Image N]` chip (1-based) when it is clicked.
    on_image_click: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    /// Hover state for `[Image N]` chips plus the images their cards show.
    image_hover: Option<(
        gpui::Entity<crate::common::image_hover::ImageChipHover>,
        Vec<console_core::ImageAttachment>,
    )>,
    /// Hover state for pasted-text and file chips.
    text_hover: Option<gpui::Entity<crate::common::text_hover::TextChipHover>>,
    last_layout: std::cell::RefCell<Option<gpui::TextLayout>>,
    /// Bare URLs underlined and clickable, like assistant links (user prompts).
    link_handler: Option<LinkHandler>,
}

impl InlineFileMentionText {
    pub(crate) fn new(text: impl Into<String>, mentions: Vec<InlineFileMention>) -> Self {
        Self {
            text: text.into(),
            mentions,
            selection: None,
            on_image_click: None,
            image_hover: None,
            text_hover: None,
            last_layout: std::cell::RefCell::new(None),
            link_handler: None,
        }
    }

    pub(crate) fn link_handler(mut self, handler: Option<LinkHandler>) -> Self {
        self.link_handler = handler;
        self
    }

    pub(crate) fn text_hover(
        mut self,
        state: gpui::Entity<crate::common::text_hover::TextChipHover>,
    ) -> Self {
        self.text_hover = Some(state);
        self
    }

    pub(crate) fn image_hover(
        mut self,
        state: gpui::Entity<crate::common::image_hover::ImageChipHover>,
        attachments: Vec<console_core::ImageAttachment>,
    ) -> Self {
        self.image_hover = Some((state, attachments));
        self
    }

    pub(crate) fn on_image_click(
        mut self,
        handler: Rc<dyn Fn(usize, &mut Window, &mut App)>,
    ) -> Self {
        self.on_image_click = Some(handler);
        self
    }

    /// Make this text selectable inside the transcript: its flat text and
    /// layout join the frame's selection registry, and the active selection
    /// washes across it.
    pub(crate) fn text_layout(&self) -> gpui::TextLayout {
        // The layout is rebuilt during request_layout; callers only hold
        // this handle for hit-testing in the next frame's menu closure.
        self.last_layout
            .borrow()
            .clone()
            .unwrap_or_default()
    }

    pub(crate) fn with_selection(mut self, selection: TranscriptSelection, key: TextKey) -> Self {
        self.selection = Some((selection, key));
        self
    }
}

/// Bare web URLs in a prompt, as `(display_range, url)`: same detection as
/// the markdown linkifier (trimmed end, valid host, no `<` template),
/// skipping anything inside a mention chip. Ranges are offsets into the
/// display text InlineFileMentionText shapes (spacers/trails inserted), so
/// hit-testing and underlining share one source of truth.
pub(crate) fn bare_web_url_links(
    text: &str,
    mentions: &[InlineFileMention],
) -> Vec<(Range<usize>, String)> {
    let mut sorted: Vec<InlineFileMention> = mentions.to_vec();
    sorted.sort_by_key(|m| m.range.start);
    let mut display_text = String::with_capacity(
        text.len() + sorted.len() * (FILE_MENTION_SPACER.len() + FILE_MENTION_TRAIL.len()),
    );
    let mut chip_ranges: Vec<Range<usize>> = Vec::with_capacity(sorted.len());
    let mut last_idx = 0;
    for mention in &sorted {
        if mention.range.start < last_idx
            || mention.range.end > text.len()
            || mention.range.start >= mention.range.end
            || !text.is_char_boundary(mention.range.start)
            || !text.is_char_boundary(mention.range.end)
        {
            continue;
        }
        display_text.push_str(&text[last_idx..mention.range.start]);
        let spacer_start = display_text.len();
        display_text.push_str(FILE_MENTION_SPACER);
        let has_prefix = [
            console_shared::composer::mentions::CHAT_PATH_PREFIX,
            console_shared::composer::mentions::SKILL_PATH_PREFIX,
            console_shared::composer::mentions::MODEL_PATH_PREFIX,
        ]
        .iter()
        .any(|prefix| mention.path.starts_with(prefix));
        let shown_start = mention.range.start + usize::from(has_prefix);
        display_text.push_str(&text[shown_start..mention.range.end]);
        display_text.push_str(FILE_MENTION_TRAIL);
        chip_ranges.push(spacer_start..display_text.len());
        last_idx = mention.range.end;
    }
    if last_idx < text.len() {
        display_text.push_str(&text[last_idx..]);
    }
    let mut found = Vec::new();
    let mut cursor = 0;
    for candidate in BARE_WEB_URL.find_iter(&display_text) {
        if candidate.start() < cursor {
            continue;
        }
        let end = trimmed_bare_url_end(&display_text, candidate.start(), candidate.end());
        if end <= candidate.start() {
            continue;
        }
        let overlaps_chip = chip_ranges
            .iter()
            .any(|range| candidate.start() < range.end && end > range.start);
        let url = &display_text[candidate.start()..end];
        if overlaps_chip || display_text[candidate.end()..].starts_with('<') || !has_valid_web_host(url) {
            continue;
        }
        found.push((candidate.start()..end, url.to_owned()));
        cursor = end;
    }
    found
}

impl Element for InlineFileMentionText {
    type RequestLayoutState = InlineFileMentionLayout;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = window.text_style();
        let theme = Theme::current(cx);

        // Sort mentions by range.start and assemble display text with non-breaking spacers
        let mut sorted_mentions = self.mentions.clone();
        sorted_mentions.sort_by_key(|m| m.range.start);

        let mut display_text = String::with_capacity(
            self.text.len()
                + sorted_mentions.len() * (FILE_MENTION_SPACER.len() + FILE_MENTION_TRAIL.len()),
        );
        struct PreparedMention {
            spacer_range: Range<usize>,
            chip_range: Range<usize>,
            path: String,
        }
        let mut prepared_mentions = Vec::with_capacity(sorted_mentions.len());
        let mut last_idx = 0;

        for mention in &sorted_mentions {
            if mention.range.start < last_idx
                || mention.range.end > self.text.len()
                || mention.range.start >= mention.range.end
                || !self.text.is_char_boundary(mention.range.start)
                || !self.text.is_char_boundary(mention.range.end)
            {
                continue;
            }
            display_text.push_str(&self.text[last_idx..mention.range.start]);
            let spacer_start = display_text.len();
            display_text.push_str(FILE_MENTION_SPACER);
            let spacer_end = display_text.len();
            // Chat and skill chips show just the slug/name; the `$` or `/`
            // stays in the text sent.
            let has_prefix = [
                console_shared::composer::mentions::CHAT_PATH_PREFIX,
                console_shared::composer::mentions::SKILL_PATH_PREFIX,
                console_shared::composer::mentions::MODEL_PATH_PREFIX,
            ]
            .iter()
            .any(|prefix| mention.path.starts_with(prefix));
            let shown_start = mention.range.start + usize::from(has_prefix);
            display_text.push_str(&self.text[shown_start..mention.range.end]);
            display_text.push_str(FILE_MENTION_TRAIL);
            let chip_end = display_text.len();
            last_idx = mention.range.end;

            prepared_mentions.push(PreparedMention {
                spacer_range: spacer_start..spacer_end,
                chip_range: spacer_start..chip_end,
                path: mention.path.clone(),
            });
        }
        if last_idx < self.text.len() {
            display_text.push_str(&self.text[last_idx..]);
        }

        // Bare URLs outside mention chips: underlined, same detection as the
        // markdown linkifier. Ranges are display-text (spacer-adjusted) offsets.
        let links: Vec<(Range<usize>, String)> = if self.link_handler.is_some() {
            bare_web_url_links(&self.text, &self.mentions)
        } else {
            Vec::new()
        };

        let mut boundaries = vec![0, display_text.len()];
        for m in &prepared_mentions {
            boundaries.push(m.chip_range.start);
            boundaries.push(m.chip_range.end);
        }
        for (range, _) in &links {
            boundaries.push(range.start);
            boundaries.push(range.end);
        }
        boundaries.sort_unstable();
        boundaries.dedup();

        let runs = boundaries
            .windows(2)
            .map(|range| {
                let in_mention = prepared_mentions
                    .iter()
                    .any(|m| m.chip_range.start <= range[0] && m.chip_range.end >= range[1]);
                let in_url = links
                    .iter()
                    .any(|(link_range, _)| link_range.start <= range[0] && link_range.end >= range[1]);
                TextRun {
                    len: range[1] - range[0],
                    font: style.font(),
                    color: if in_mention {
                        theme.accent
                    } else {
                        style.color
                    },
                    background_color: None,
                    underline: (in_url && !in_mention).then(|| UnderlineStyle {
                        color: Some(style.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    strikethrough: None,
                }
            })
            .collect();

        let mut text = StyledText::new(display_text.clone()).with_runs(runs);
        *self.last_layout.borrow_mut() = Some(text.layout().clone());
        let (text_layout_id, text_layout_state) = window.with_text_style(
            Some(TextStyleRefinement {
                white_space: Some(WhiteSpace::Normal),
                ..Default::default()
            }),
            |window| text.request_layout(id, inspector_id, window, cx),
        );

        let mut mention_icons = Vec::new();
        let mut child_layout_ids = vec![text_layout_id];
        for m in prepared_mentions {
            let mut icon = div()
                .absolute()
                .child(mention_icon(&m.path, FILE_MENTION_ICON_SIZE, theme))
                .into_any_element();
            let layout_id = icon.request_layout(window, cx);
            child_layout_ids.push(layout_id);
            mention_icons.push(MentionIconLayout {
                image_number: m
                    .path
                    .strip_prefix(console_shared::composer::mentions::IMAGE_PATH_PREFIX)
                    .and_then(|n| n.parse().ok()),
                path: m.path.clone(),
                spacer_range: m.spacer_range,
                chip_range: m.chip_range,
                icon,
                layout_id,
            });
        }

        // Keep the text child in a block with a definite width. A flex parent
        // would hand it max-content width and disable soft wrapping.
        let layout_id = window.request_layout(
            gpui::Style {
                display: gpui::Display::Block,
                size: gpui::size(
                    gpui::Length::Definite(gpui::relative(1.0)),
                    gpui::Length::Auto,
                ),
                min_size: gpui::size(
                    gpui::Length::Definite(gpui::relative(0.0)),
                    gpui::Length::Auto,
                ),
                ..Default::default()
            },
            child_layout_ids,
            cx,
        );

        (
            layout_id,
            InlineFileMentionLayout {
                text,
                text_layout_state,
                mention_icons,
                flat_text: display_text,
                selection: self.selection.take(),
                links,
            },
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<gpui::Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        layout_state.text.prepaint(
            None,
            None,
            bounds,
            &mut layout_state.text_layout_state,
            window,
            cx,
        );

        let layout = layout_state.text.layout().clone();
        let icon_size = px(FILE_MENTION_ICON_SIZE);
        for mention_icon in &mut layout_state.mention_icons {
            let rects = range_rects(&layout, &mention_icon.spacer_range, 0.0, 2.0);
            let Some(first_rect) = rects.first() else {
                continue;
            };
            let icon_origin = point(
                first_rect.origin.x + px(3.0),
                first_rect.origin.y
                    + (first_rect.size.height - icon_size) / 2.0
                    + px(FILE_MENTION_ICON_Y_NUDGE),
            );
            let child_origin = window.layout_bounds(mention_icon.layout_id).origin;
            let offset = icon_origin - child_origin;
            window.with_element_offset(
                gpui::Point::new(offset.x.round(), offset.y.round()),
                |window| mention_icon.icon.prepaint(window, cx),
            );
        }

        if let Some(state) = &self.text_hover {
            let theme = Theme::current(cx);
            let icons = &layout_state.mention_icons;
            let card = crate::common::text_hover::open_card(
                state,
                |path| {
                    let chip = icons.iter().find(|m| m.path == path)?;
                    range_rects(&layout, &chip.chip_range, 0.0, 2.0)
                        .first()
                        .copied()
                },
                theme,
                cx,
            );
            if let Some(mut card) = card {
                card.layout_as_root(
                    gpui::size(
                        gpui::AvailableSpace::Definite(window.viewport_size().width),
                        gpui::AvailableSpace::Definite(window.viewport_size().height),
                    ),
                    window,
                    cx,
                );
                window.defer_draw(card, gpui::Point::default(), 100, None);
            }
        }

        if let Some((state, attachments)) = &self.image_hover {
            let theme = Theme::current(cx);
            let icons = &layout_state.mention_icons;
            let card = state.update(cx, |hover, _| {
                hover.card(
                    attachments,
                    |number| {
                        let chip = icons.iter().find(|m| m.image_number == Some(number))?;
                        range_rects(&layout, &chip.chip_range, 0.0, 2.0)
                            .first()
                            .copied()
                    },
                    theme,
                )
            });
            if let Some(mut card) = card {
                // `defer_draw` expects a laid-out element; a bare one panics in prepaint.
                card.layout_as_root(
                    gpui::size(
                        gpui::AvailableSpace::Definite(window.viewport_size().width),
                        gpui::AvailableSpace::Definite(window.viewport_size().height),
                    ),
                    window,
                    cx,
                );
                window.defer_draw(card, gpui::Point::default(), 100, None);
            }
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<gpui::Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = Theme::current(cx);
        let (mention_bg, mention_border, _) = file_mention_colors(theme);
        let layout = layout_state.text.layout().clone();

        for mention_icon in &layout_state.mention_icons {
            let rects = range_rects(&layout, &mention_icon.chip_range, 0.0, 2.0);
            for rect in rects {
                window.paint_quad(quad(
                    rect,
                    px(FILE_MENTION_RADIUS),
                    mention_bg,
                    px(1.0),
                    mention_border,
                    BorderStyle::default(),
                ));
            }
        }

        // Transcript selection: the active range washes under this text and
        // the element joins the frame's registry so drags resolve across it.
        if let Some((selection, key)) = &layout_state.selection {
            if let Some(range) = selection.selection.borrow().wash_range(key) {
                let wash = Palette::from_theme(&theme).selection;
                for rect in range_rects(&layout, &range, 0.0, 0.0) {
                    window.paint_quad(quad(
                        rect,
                        px(0.0),
                        wash,
                        px(0.0),
                        gpui::transparent_black(),
                        BorderStyle::default(),
                    ));
                }
            }
            selection.registry.borrow_mut().push(RegisteredText {
                key: key.clone(),
                text: Rc::from(layout_state.flat_text.as_str()),
                block_break: false,
                geometry: layout.clone(),
            });
        }

        layout_state.text.paint(
            None,
            None,
            layout.bounds(),
            &mut layout_state.text_layout_state,
            &mut (),
            window,
            cx,
        );

        // Bare URLs: pointer cursor, plain click opens (unlike markdown,
        // whose plain click moves the selection anchor). Cmd/Ctrl-click also
        // opens, matching them. The context menu lives in UserMessageBubble.
        if let Some(handler) = self.link_handler.clone() {
            let laid_out = layout.clone();
            let link_ranges: Vec<(Range<usize>, String)> = layout_state.links.clone();
            let mouse = window.mouse_position();
            if link_ranges
                .iter()
                .any(|(range, _)| range_rects(&laid_out, range, 0.0, 0.0).iter().any(|r| r.contains(&mouse)))
            {
                window.set_window_cursor_style(gpui::CursorStyle::PointingHand);
            }
            window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, window, cx| {
                if phase != gpui::DispatchPhase::Bubble
                    || event.button != gpui::MouseButton::Left
                {
                    return;
                }
                let index = laid_out.index_for_position(event.position).unwrap_or_else(|i| i);
                if let Some((_, url)) = link_ranges.iter().find(|(range, _)| range.contains(&index)) {
                    let url = url.clone();
                    handler(&url, window, cx);
                    cx.stop_propagation();
                }
            });
        }
        for mention_icon in &mut layout_state.mention_icons {
            mention_icon.icon.paint(window, cx);
        }

        if let Some(state) = self.text_hover.clone() {
            let chips: Vec<(String, Vec<Bounds<gpui::Pixels>>)> = layout_state
                .mention_icons
                .iter()
                .filter(|m| crate::common::text_hover::previewable(&m.path))
                .map(|m| {
                    (
                        m.path.clone(),
                        range_rects(&layout, &m.chip_range, 0.0, 2.0),
                    )
                })
                .collect();
            crate::common::text_hover::dismiss_on_scroll(window, state.clone());
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _window, cx| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                let hovered = chips
                    .iter()
                    .find(|(_, rects)| rects.iter().any(|r| r.contains(&event.position)))
                    .map(|(path, _)| path.clone());
                state.update(cx, |hover, cx| hover.hover_chip(hovered, cx));
            });
        }

        if self.on_image_click.is_some() || self.image_hover.is_some() {
            let chips: Vec<(usize, Vec<Bounds<gpui::Pixels>>)> = layout_state
                .mention_icons
                .iter()
                .filter_map(|m| {
                    Some((
                        m.image_number?,
                        range_rects(&layout, &m.chip_range, 0.0, 2.0),
                    ))
                })
                .collect();
            let mouse = window.mouse_position();
            if chips
                .iter()
                .any(|(_, rects)| rects.iter().any(|r| r.contains(&mouse)))
            {
                window.set_window_cursor_style(gpui::CursorStyle::PointingHand);
            }
            if let Some(handler) = self.on_image_click.clone() {
                let state = self.image_hover.as_ref().map(|(state, _)| state.clone());
                let chips = chips.clone();
                window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Bubble
                        || event.button != gpui::MouseButton::Left
                    {
                        return;
                    }
                    if let Some((number, _)) = chips
                        .iter()
                        .find(|(_, rects)| rects.iter().any(|r| r.contains(&event.position)))
                    {
                        if let Some(state) = &state {
                            state.update(cx, |hover, cx| hover.dismiss(cx));
                        }
                        handler(*number, window, cx);
                    }
                });
            }
            if let Some((state, _)) = self.image_hover.clone() {
                crate::common::image_hover::dismiss_on_scroll(window, state.clone());
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _window, cx| {
                    if phase != gpui::DispatchPhase::Bubble {
                        return;
                    }
                    let hovered = chips
                        .iter()
                        .find(|(_, rects)| rects.iter().any(|r| r.contains(&event.position)))
                        .map(|(number, _)| *number);
                    state.update(cx, |hover, cx| hover.hover(hovered, cx));
                });
            }
        }
    }
}
