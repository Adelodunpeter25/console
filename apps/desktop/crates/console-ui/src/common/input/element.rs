use gpui::{
    App, BorderStyle, Bounds, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, MouseMoveEvent, PaintQuad,
    ParentElement, Pixels, Point, ScrollHandle, Styled, StyledText, TextLayout, TextRun,
    TextStyleRefinement, WhiteSpace, Window, fill, point, px, quad, size,
};

use super::text_runs::{SearchPaint, input_text_runs};
use super::{ComposerInput, ComposerMention, FieldMode, MentionChipStatus};
use crate::common::file_mention_chip::{
    FILE_MENTION_ICON_Y_NUDGE, FILE_MENTION_RADIUS, file_mention_colors,
};
use crate::theme::Theme;

const MENTION_ICON_CELL: Pixels = px(22.0);

/// Icon slot drawn before a chip's label: non-breaking, so the icon wraps with
/// its label instead of being left behind (and clipped) at the row's edge.
const MENTION_ICON_SLOT: &str = "\u{2007}\u{2007}\u{2007}";

/// `content` as drawn: the spaces before each chip label become the icon slot.
/// The slot replaces exactly as many bytes, so every offset into `content`
/// holds for the drawn text too.
fn glue_mention_leads(content: &str, mentions: &[ComposerMention]) -> String {
    let mut drawn = content.to_owned();
    for mention in mentions {
        let Some(slot) = mention
            .range
            .start
            .checked_sub(MENTION_ICON_SLOT.len())
            .map(|start| start..mention.range.start)
        else {
            continue;
        };
        if drawn
            .get(slot.clone())
            .is_some_and(|lead| lead.bytes().all(|b| b == b' '))
        {
            drawn.replace_range(slot, MENTION_ICON_SLOT);
        }
    }
    drawn
}

/// A chip's pill boxes, one per row its label covers, and the icon cell that
/// leads the first. The cell narrows rather than overhang the text's left edge.
pub(crate) fn mention_chip_rects(
    layout: &TextLayout,
    range: &std::ops::Range<usize>,
) -> (Vec<Bounds<Pixels>>, Option<Bounds<Pixels>>) {
    let mut rects = crate::markdown::render::range_rects(layout, range, 3.0, 1.0);
    let cell = rects.first_mut().map(|first| {
        let width = (first.origin.x - layout.bounds().left())
            .min(MENTION_ICON_CELL)
            .max(px(COMPOSER_MENTION_ICON_SIZE + 2.0));
        first.origin.x -= width;
        first.size.width += width;
        Bounds::new(first.origin, size(width, first.size.height))
    });
    (rects, cell)
}

/// Sized to the composer's 13.5px text; the shared 11px chip icon reads too small here.
const COMPOSER_MENTION_ICON_SIZE: f32 = 14.0;

pub(crate) fn visual_row_count(layout: &TextLayout) -> usize {
    layout
        .line_layouts()
        .iter()
        .map(|line| line.wrap_boundaries().len() + 1)
        .sum()
}

/// Resolve the closest caret offset on one rendered row for a desired x.
/// GPUI's whole-text `position_for_index` intentionally gives a soft-wrap
/// boundary to the preceding row, so this works against the concrete wrapped
/// row and returns its unambiguous caret x as well as the byte offset.
pub(crate) fn visual_row_offset_for_x(
    layout: &TextLayout,
    visual_row: usize,
    goal_x: Pixels,
) -> Option<(usize, Pixels)> {
    let line_height = layout.line_height();
    let mut first_visual_row = 0;
    let mut first_byte = 0;

    for line in layout.line_layouts() {
        let line_row_count = line.wrap_boundaries().len() + 1;
        if visual_row < first_visual_row + line_row_count {
            let row_in_line = visual_row - first_visual_row;
            let local_offset = line
                .closest_index_for_position(
                    point(goal_x, line_height * (row_in_line as f32 + 0.5)),
                    line_height,
                )
                .unwrap_or_else(|offset| offset);
            let row_start = row_in_line
                .checked_sub(1)
                .and_then(|boundary_index| line.wrap_boundaries().get(boundary_index))
                .map(|boundary| {
                    line.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index
                })
                .unwrap_or(0);
            let cursor_x = line.unwrapped_layout.x_for_index(local_offset)
                - line.unwrapped_layout.x_for_index(row_start);
            return Some((first_byte + local_offset, cursor_x));
        }
        first_visual_row += line_row_count;
        // TextLayout separates its newline-delimited shaped lines by the one
        // source byte occupied by `\n`.
        first_byte += line.len() + 1;
    }
    None
}

pub(crate) fn cursor_should_be_visible(
    window_active: bool,
    input_focused: bool,
    context_menu_preserves_focus: bool,
    blink_visible: bool,
) -> bool {
    window_active && (context_menu_preserves_focus || (input_focused && blink_visible))
}

/// Horizontal scroll for a focused single-line field, reconciled every frame
/// against the selection the way Zed's `autoscroll_horizontally` resolves an
/// autoscroll request. `start_x`/`head_x`/`end_x` are text-relative pixel
/// positions of the selection edges (all equal for a caret), `em` is one
/// character advance of lookahead kept past the caret, and `previous` is last
/// frame's scroll, moved as little as possible:
/// - a caret, or a selection that fits, is revealed whole plus the lookahead;
/// - a partial selection too wide to fit follows its head, the way a native
///   field tracks shift+End;
/// - a whole-content selection holds still — native `selectAll` never moves
///   the view, which keeps the focus shortcut on the address bar showing the host.
pub(crate) fn single_line_scroll(
    previous: Pixels,
    viewport: Pixels,
    em: Pixels,
    text_width: Pixels,
    (start_x, head_x, end_x): (Pixels, Pixels, Pixels),
    whole_content_selected: bool,
) -> Pixels {
    let max_scroll = (text_width + em - viewport).max(px(0.));
    let scroll = previous.min(max_scroll).max(px(0.));
    let (target_left, target_right) = if end_x - start_x + em <= viewport {
        (start_x, end_x + em)
    } else if whole_content_selected {
        return scroll;
    } else {
        (head_x, head_x + em)
    };
    if target_left < scroll {
        target_left
    } else if target_right > scroll + viewport {
        target_right - viewport
    } else {
        scroll
    }
}

/// Vertical analogue of [`single_line_scroll`] for a composer-mode field
/// capped at [`COMPOSER_MAX_HEIGHT`]: scroll the viewport the minimum needed
/// to keep the caret inside it. `caret_top` is the caret's window position in
/// this frame's already-scrolled layout, and the container consumed this
/// frame's offset before prepainting children, so a correction lands on the
/// next frame — which this requests.
pub(crate) fn follow_caret(
    caret_top: Point<Pixels>,
    line_height: Pixels,
    scroll_handle: &ScrollHandle,
    window: &mut Window,
) {
    let viewport = scroll_handle.bounds();
    if viewport.size.height <= px(0.) {
        return;
    }
    let offset = scroll_handle.offset();
    let mut y = offset.y;
    let caret_bottom = caret_top.y + line_height;
    if caret_bottom > viewport.bottom() {
        y -= caret_bottom - viewport.bottom();
    } else if caret_top.y < viewport.top() {
        y += viewport.top() - caret_top.y;
    }
    let y = y.clamp(-scroll_handle.max_offset().y, px(0.));
    if (y - offset.y).abs() > px(0.5) {
        scroll_handle.set_offset(point(offset.x, y));
        window.request_animation_frame();
    }
}

pub(crate) struct InputElement {
    pub(crate) input: Entity<ComposerInput>,
}

impl InputElement {
    /// For a single-line (search-mode) field, the bounds the text is actually
    /// laid out at: the unwrapped line anchored `scroll_offset` left of the
    /// clipped viewport so the caret stays in view. `None` for wrapping
    /// fields, which lay out at their element bounds. Also reconciles the
    /// scroll for this frame, so the caller must prepaint at the returned
    /// bounds for index↔position math to agree with what is painted.
    fn single_line_text_bounds(
        &self,
        bounds: Bounds<Pixels>,
        layout_state: &mut InputLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        let (focused, selection, whole_content_selected, previous_scroll) = {
            let input = self.input.read(cx);
            if input.mode != FieldMode::Search {
                return None;
            }
            (
                input.is_visually_focused(window),
                (
                    input.selected_range.start,
                    input.cursor_offset(),
                    input.selected_range.end,
                ),
                !input.content.is_empty() && input.selected_range == (0..input.content.len()),
                input.scroll_offset,
            )
        };
        // Anchor the line at the natural origin first so index → position
        // can measure it; the definitive prepaint happens at the scrolled
        // origin returned from here.
        layout_state.text.prepaint(
            None,
            None,
            bounds,
            &mut layout_state.text_layout_state,
            window,
            cx,
        );
        let layout = layout_state.text.layout().clone();
        let x_for_index = |index: usize| {
            layout
                .position_for_index(index)
                .map_or(px(0.), |position| position.x - bounds.origin.x)
        };
        let text_width = x_for_index(layout.len());
        let scroll = if focused {
            let style = window.text_style();
            let font_id = window.text_system().resolve_font(&style.font());
            let font_size = style.font_size.to_pixels(window.rem_size());
            let em = window
                .text_system()
                .em_advance(font_id, font_size)
                .unwrap_or(px(8.));
            single_line_scroll(
                previous_scroll,
                bounds.size.width,
                em,
                text_width,
                (
                    x_for_index(selection.0),
                    x_for_index(selection.1),
                    x_for_index(selection.2),
                ),
                whole_content_selected,
            )
        } else {
            px(0.)
        };
        self.input
            .update(cx, |input, _| input.scroll_offset = scroll);
        Some(Bounds::new(
            point(bounds.origin.x - scroll, bounds.origin.y),
            size(bounds.size.width.max(text_width), bounds.size.height),
        ))
    }
}

pub(crate) struct MentionIconLayout {
    pub(crate) range: std::ops::Range<usize>,
    pub(crate) icon: gpui::AnyElement,
    pub(crate) _layout_id: LayoutId,
}

pub(crate) struct InputLayoutState {
    pub(crate) text: StyledText,
    pub(crate) text_layout_state: (),
    pub(crate) mention_icons: Vec<MentionIconLayout>,
}

pub(crate) struct PrepaintState {
    pub(crate) cursor: Option<PaintQuad>,
}

impl Element for InputElement {
    type RequestLayoutState = InputLayoutState;
    type PrepaintState = PrepaintState;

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
        let (display_text, runs, mentions_to_layout) = {
            let input = self.input.read(cx);
            let content = if input.masked {
                gpui::SharedString::from("*".repeat(input.content.len()))
            } else if input.mode == FieldMode::Composer && !input.mentions.is_empty() {
                glue_mention_leads(&input.content, &input.mentions).into()
            } else {
                input.content.clone()
            };
            let style = window.text_style();
            let theme = Theme::current(cx);
            let content_is_empty = content.is_empty();
            let (display_text, text_color, selected_range, marked_range) = if content_is_empty {
                (input.placeholder.clone(), theme.text_ghost, None, None)
            } else {
                (
                    content,
                    style.color,
                    Some(&input.selected_range),
                    input.marked_range.as_ref(),
                )
            };
            let base_run = TextRun {
                len: display_text.len(),
                font: style.font(),
                color: text_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let palette = crate::markdown::render::Palette::from_theme(&theme);
            let search = if content_is_empty {
                SearchPaint::none()
            } else {
                SearchPaint {
                    matches: &input.search_matches,
                    active: input
                        .active_search_match
                        .and_then(|index| input.search_matches.get(index)),
                    match_color: theme.warning.opacity(0.22),
                    active_color: theme.warning.opacity(0.5),
                }
            };
            let runs = input_text_runs(
                &display_text,
                base_run,
                selected_range,
                marked_range,
                theme.selection,
                if content_is_empty {
                    &[]
                } else {
                    &input.highlight
                },
                |capture| palette.capture_color(capture),
                search,
                if content_is_empty || input.mode != FieldMode::Composer {
                    &[]
                } else {
                    &input.mentions
                },
                theme.accent,
                file_mention_colors(theme).0,
                &input.mention_styles(&theme),
            );
            let mentions_to_layout =
                if input.mode == FieldMode::Composer && !input.mentions.is_empty() {
                    input
                        .mentions
                        .iter()
                        .filter(|m| m.range.end <= input.content.len())
                        .cloned()
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
            (display_text, runs, mentions_to_layout)
        };

        let mut text = StyledText::new(display_text).with_runs(runs);
        // Push WhiteSpace::Normal onto the text-style stack before calling
        // StyledText::request_layout. StyledText captures window.text_style()
        // at layout time to decide its wrap_width. Without this the inherited
        // style is Nowrap and long lines overflow the composer horizontally.
        let (text_layout_id, text_layout_state) = {
            let mode = self.input.read(cx).mode;
            if mode == FieldMode::Composer {
                window.with_text_style(
                    Some(TextStyleRefinement {
                        white_space: Some(WhiteSpace::Normal),
                        ..Default::default()
                    }),
                    |window| text.request_layout(id, inspector_id, window, cx),
                )
            } else {
                text.request_layout(id, inspector_id, window, cx)
            }
        };
        if mentions_to_layout.is_empty() {
            return (
                text_layout_id,
                InputLayoutState {
                    text,
                    text_layout_state,
                    mention_icons: Vec::new(),
                },
            );
        }

        let mut mention_icons = Vec::new();
        let mut child_layout_ids = vec![text_layout_id];
        let theme = Theme::current(cx);
        let hovered_mention = self.input.read(cx).hovered_mention;
        for (mention_index, mention) in mentions_to_layout.into_iter().enumerate() {
            let hovered = hovered_mention == Some(mention_index);
            let status = self
                .input
                .read(cx)
                .mention_statuses
                .get(&mention.path)
                .copied();
            let mut icon = gpui::div()
                .absolute()
                .child(if hovered {
                    crate::primitives::app_icon(
                        crate::primitives::IconName::Close,
                        COMPOSER_MENTION_ICON_SIZE,
                        theme.text,
                    )
                    .into_any_element()
                } else {
                    match status {
                        Some(MentionChipStatus::Uploading) => crate::primitives::motion::spin(
                            crate::primitives::IconName::LoaderCircle,
                            COMPOSER_MENTION_ICON_SIZE,
                            theme.text_secondary,
                        )
                        .into_any_element(),
                        Some(MentionChipStatus::Failed) => crate::primitives::app_icon(
                            crate::primitives::IconName::TriangleAlert,
                            COMPOSER_MENTION_ICON_SIZE,
                            theme.danger,
                        )
                        .into_any_element(),
                        None => crate::common::file_mention_chip::mention_icon(
                            &mention.path,
                            COMPOSER_MENTION_ICON_SIZE,
                            theme,
                        )
                        .into_any_element(),
                    }
                })
                .into_any_element();
            let icon_layout_id = icon.request_layout(window, cx);
            child_layout_ids.push(icon_layout_id);
            mention_icons.push(MentionIconLayout {
                range: mention.range,
                icon,
                _layout_id: icon_layout_id,
            });
        }

        // When mention icons are present, place them in a Block container so
        // the text child continues to receive a Definite available width from
        // the block layout engine. (A Flex container would convert Definite
        // width to MaxContent along the main axis, disabling text wrapping).
        let layout_id = window.request_layout(
            gpui::Style {
                display: gpui::Display::Block,
                size: gpui::size(gpui::Length::Definite(gpui::relative(1.0)), gpui::auto()),
                min_size: gpui::size(gpui::Length::Definite(gpui::relative(0.0)), gpui::auto()),
                ..Default::default()
            },
            child_layout_ids,
            cx,
        );

        (
            layout_id,
            InputLayoutState {
                text,
                text_layout_state,
                mention_icons,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let text_bounds = self
            .single_line_text_bounds(bounds, layout_state, window, cx)
            .unwrap_or(bounds);
        layout_state.text.prepaint(
            None,
            None,
            text_bounds,
            &mut layout_state.text_layout_state,
            window,
            cx,
        );
        let theme = Theme::current(cx);
        let layout = layout_state.text.layout().clone();
        let (cursor_position, cursor, follow) = {
            let input = self.input.read(cx);
            let cursor = input.cursor_offset();
            let cursor_visible = cursor_should_be_visible(
                window.is_window_active(),
                input.focus_handle.is_focused(window),
                input.context_menu_preserves_visual_focus(),
                input.blink_cursor.read(cx).visible(),
            );
            // The caret's position feeds both its painted quad and the capped
            // viewport's follow below, so resolve it regardless of blink
            // phase or selection.
            let cursor_position = input
                .vertical_navigation
                .filter(|navigation| {
                    navigation.cursor_offset == cursor
                        && navigation.layout_width == layout.bounds().size.width
                })
                .map(|navigation| {
                    point(
                        layout.bounds().left() + navigation.cursor_x,
                        layout.bounds().top() + layout.line_height() * navigation.visual_row as f32,
                    )
                })
                .or_else(|| layout.position_for_index(cursor));
            let quad = (input.selected_range.is_empty() && cursor_visible)
                .then_some(cursor_position)
                .flatten()
                .map(|cursor_position| {
                    let line_height = layout.line_height();
                    let cursor_height = (line_height - px(4.0)).max(px(14.0)).min(px(16.0));
                    let offset_y = (line_height - cursor_height) / 2.0;
                    let aligned_origin = point(cursor_position.x, cursor_position.y + offset_y);
                    fill(
                        Bounds::new(aligned_origin, size(px(1.5), cursor_height)),
                        theme.accent,
                    )
                });
            let follow = (input.mode == FieldMode::Composer).then(|| {
                (
                    (cursor, input.content.len(), layout.bounds().size.width),
                    input.caret_reconciled,
                    input.scroll_handle.clone(),
                )
            });
            (cursor_position, quad, follow)
        };
        if let Some((follow_state, reconciled, scroll_handle)) = follow
            && reconciled != Some(follow_state)
        {
            if let Some(position) = cursor_position {
                follow_caret(position, layout.line_height(), &scroll_handle, window);
            }
            self.input
                .update(cx, |input, _| input.caret_reconciled = Some(follow_state));
        }
        let icon_size = px(COMPOSER_MENTION_ICON_SIZE);
        for mention_icon in &mut layout_state.mention_icons {
            let layout = layout_state.text.layout();
            if let (_, Some(cell)) = mention_chip_rects(layout, &mention_icon.range) {
                let icon_origin = point(
                    cell.origin.x + (cell.size.width - icon_size) / 2.0,
                    cell.origin.y
                        + (cell.size.height - icon_size) / 2.0
                        + px(FILE_MENTION_ICON_Y_NUDGE),
                );
                let child_origin = window.layout_bounds(mention_icon._layout_id).origin;
                let offset = icon_origin - child_origin;
                window.with_element_offset(
                    Point::new(offset.x.round(), offset.y.round()),
                    |window| {
                        mention_icon.icon.prepaint(window, cx);
                    },
                );
            }
        }
        PrepaintState { cursor }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let input = self.input.read(cx);
        let focus_handle = input.focus_handle.clone();
        let visually_focused = input.is_visually_focused(window);
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        // Element-level mouse listeners are hitbox-gated, so a drag that
        // leaves the field would freeze the selection at the border. Track
        // the drag window-level instead — like a native text view, the
        // selection keeps extending outside the bounds because
        // index_for_mouse_position clamps an outside point to the nearest
        // line edge (above maps to the start, below to the end).
        window.on_mouse_event({
            let input = self.input.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let dragging = {
                    let input = input.read(cx);
                    input.is_selecting || input.pending_drag_move.is_some()
                };
                if dragging {
                    input.update(cx, |input, cx| input.on_mouse_move(event, window, cx));
                    return;
                }
                let hovered = input
                    .read(cx)
                    .mention_chip_at(event.position)
                    .map(|(index, _)| index);
                if input.read(cx).hovered_mention != hovered {
                    input.update(cx, |input, cx| {
                        input.hovered_mention = hovered;
                        cx.notify();
                        let image = hovered
                            .and_then(|index| input.mentions.get(index))
                            .and_then(|m| m.image_number());
                        input
                            .image_hover
                            .update(cx, |hover, cx| hover.hover(image, cx));
                        let path = hovered
                            .and_then(|index| input.mentions.get(index))
                            .map(|m| m.path.clone())
                            .filter(|p| crate::common::text_hover::previewable(p));
                        input
                            .text_hover
                            .update(cx, |hover, cx| hover.hover_chip(path, cx));
                    });
                }
            }
        });
        crate::common::image_hover::dismiss_on_scroll(window, input.image_hover.clone());
        crate::common::text_hover::dismiss_on_scroll(window, input.text_hover.clone());
        let theme = Theme::current(cx);
        // The cursor style may only be set while painting, not from the move handler.
        if let Some((_, true)) = input.mention_chip_at(window.mouse_position()) {
            window.set_window_cursor_style(gpui::CursorStyle::PointingHand);
        }
        let layout = layout_state.text.layout();
        if !input.selected_range.is_empty() {
            let selection_rects =
                crate::markdown::render::range_rects(layout, &input.selected_range, 0.0, 3.5);
            for rect in selection_rects {
                window.paint_quad(quad(
                    rect,
                    px(3.0),
                    theme.selection,
                    px(0.0),
                    gpui::transparent_black(),
                    BorderStyle::default(),
                ));
            }
        }
        if input.mode == FieldMode::Composer && !input.mentions.is_empty() {
            let (mention_bg, mention_border, _) = file_mention_colors(theme);
            for (mention_idx, mention) in input.mentions.iter().enumerate() {
                if mention.range.end > input.content.len() {
                    continue;
                }
                let (rects, cell) = mention_chip_rects(layout, &mention.range);
                let hovered_cell = cell
                    .filter(|_| input.hovered_mention == Some(mention_idx))
                    .map(|cell| (cell, theme.overlay));
                for (rect, background) in hovered_cell
                    .into_iter()
                    .chain(rects.into_iter().map(|rect| (rect, mention_bg)))
                {
                    window.paint_quad(quad(
                        rect,
                        px(FILE_MENTION_RADIUS),
                        background,
                        px(1.0),
                        mention_border,
                        BorderStyle::default(),
                    ));
                }
            }
        }
        layout_state.text.paint(
            None,
            None,
            bounds,
            &mut layout_state.text_layout_state,
            &mut (),
            window,
            cx,
        );
        for mention_icon in &mut layout_state.mention_icons {
            mention_icon.icon.paint(window, cx);
        }
        if visually_focused && let Some(cursor) = prepaint.cursor.take() {
            window.paint_quad(cursor);
        }
        let text_layout = layout_state.text.layout().clone();
        self.input.update(cx, |input, _| {
            input.last_layout = Some(text_layout);
        });
    }
}
