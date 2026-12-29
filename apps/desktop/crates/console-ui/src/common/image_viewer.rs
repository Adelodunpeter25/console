//! Fullscreen image viewer: fit-to-window by default, with wheel/pinch zoom
//! and drag-to-pan.
//!
//! The image is painted by a canvas that owns its geometry rather than being
//! laid out by the element tree, because a plain `img` can express neither of
//! the two things this needs:
//!
//! - A transform. Zoom and pan are a scale plus an offset, not a size.
//! - A correct HiDPI base size. `ObjectFit::ScaleDown` compares the image's
//!   *device* pixels against the element's *logical* bounds, so on a 2x display
//!   it enlarges an image that already fit. `fit_scale` divides the window's
//!   scale factor out, so 100% zoom means one image pixel per logical point.
//!
//! `ImageViewerState` holds the zoom and pan. It lives in the app so it
//! survives the re-render every wheel tick and mouse move triggers, and keeps
//! the arithmetic out of the element.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, Bounds, Context, Corners, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, PinchEvent, Pixels, Point, Render, RenderOnce, ScrollDelta,
    ScrollEvent, SharedString, Size, Styled, Window, canvas, div, point, prelude::*, px, size,
};

use crate::primitives::{IconName, app_icon, paint_grid};
use crate::theme::Theme;

/// Zoom floor and ceiling, relative to fit-to-window (1.0).
const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 8.0;
/// What one wheel notch or pinch step multiplies the zoom by.
const STEP: f32 = 1.12;
/// How far the pointer may travel with the button held before the gesture
/// counts as a drag rather than a click.
const DRAG_SLOP: f32 = 3.0;
/// Zoom and pan for one open viewer. Reset every time a new image opens.
#[derive(Clone, Debug)]
pub struct ImageViewerState {
    /// Zoom relative to fit-to-window. Always finite; "actual size" is the
    /// separate flag below because it depends on the image's own scale, which
    /// only the viewer knows once it has measured the window.
    zoom: f32,
    actual_size: bool,
    pan: Point<Pixels>,
    /// Where the pointer was when the current drag leg started, plus whether
    /// it has moved past [`DRAG_SLOP`] yet. None between gestures.
    drag: Option<(Point<Pixels>, bool)>,
}

impl Default for ImageViewerState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            actual_size: false,
            pan: point(px(0.0), px(0.0)),
            drag: None,
        }
    }
}

impl ImageViewerState {
    /// The zoom this state asks for, given how much the image had to shrink
    /// to fit the window. This is the only place the "actual size" flag turns
    /// into a number, because only the viewer has measured the image.
    pub fn effective_zoom(&self, fit: f32) -> f32 {
        if !self.actual_size {
            return self.zoom;
        }
        if fit <= 0.0 {
            return 1.0;
        }
        (1.0 / fit).clamp(MIN_ZOOM, MAX_ZOOM)
    }

    pub fn pan(&self) -> Point<Pixels> {
        self.pan
    }

    /// Multiply the zoom, keeping it inside the allowed range. `base` is the
    /// effective zoom in force, since this state cannot resolve one on its own.
    /// Returns whether anything changed, so a no-op tick at the limit can skip
    /// a repaint.
    pub fn zoom_by(&mut self, base: f32, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let next = (base * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        if next == self.zoom && !self.actual_size {
            return false;
        }
        self.zoom = next;
        self.actual_size = false;
        // A pan only means something while the image overflows; collapsing
        // back to fit should recenter rather than keep an offset.
        if next <= 1.0 {
            self.pan = point(px(0.0), px(0.0));
        }
        true
    }

    /// Jump between fit-to-window and actual size, the double-click gesture.
    pub fn toggle_actual_size(&mut self) {
        let zoomed_in = self.actual_size || self.zoom > 1.0 + f32::EPSILON;
        self.actual_size = !zoomed_in;
        self.zoom = 1.0;
        self.pan = point(px(0.0), px(0.0));
    }

    pub fn begin_drag(&mut self, at: Point<Pixels>) {
        self.drag = Some((at, false));
    }

    /// Track the pointer. Returns whether the pan moved, which also tells the
    /// caller the gesture is a drag now rather than a click.
    pub fn drag_to(&mut self, at: Point<Pixels>) -> bool {
        let Some((from, moved)) = self.drag else {
            return false;
        };
        let dx = at.x - from.x;
        let dy = at.y - from.y;
        let moved = moved || dx.abs() > px(DRAG_SLOP) || dy.abs() > px(DRAG_SLOP);
        self.drag = Some((at, moved));
        if !moved {
            return false;
        }
        self.pan = point(self.pan.x + dx, self.pan.y + dy);
        true
    }

    /// End the gesture. Returns whether it was a click (the pointer never
    /// travelled far enough to be a drag), so a backdrop click can dismiss
    /// without a pan ever closing the viewer.
    pub fn end_drag(&mut self) -> bool {
        match self.drag.take() {
            Some((_, moved)) => !moved,
            None => false,
        }
    }
}

/// The scale that fits an image inside a frame without ever enlarging it, so
/// an image smaller than the window opens at its own size instead of stretched.
pub fn fit_scale(frame: Size<Pixels>, image: Size<Pixels>) -> f32 {
    if f32::from(image.width) <= 0.0 || f32::from(image.height) <= 0.0 {
        return 1.0;
    }
    let x = f32::from(frame.width) / f32::from(image.width);
    let y = f32::from(frame.height) / f32::from(image.height);
    x.min(y).min(1.0)
}

/// Where the image paints: centered in the frame, scaled by `fit * zoom`, then
/// panned. The pan is clamped per axis so the image can never be dragged out
/// of reach: an axis that still fits stays centered, and an axis that
/// overflows stops at its own edge.
pub fn image_bounds(
    frame: Bounds<Pixels>,
    image: Size<Pixels>,
    fit: f32,
    zoom: f32,
    pan: Point<Pixels>,
) -> Bounds<Pixels> {
    let scale = fit * zoom;
    let natural = size(image.width * scale, image.height * scale);
    let slack_x = (natural.width - frame.size.width) / 2.0;
    let slack_y = (natural.height - frame.size.height) / 2.0;
    let pan_x = if slack_x > px(0.0) {
        pan.x.clamp(-slack_x, slack_x)
    } else {
        px(0.0)
    };
    let pan_y = if slack_y > px(0.0) {
        pan.y.clamp(-slack_y, slack_y)
    } else {
        px(0.0)
    };
    Bounds::new(
        point(
            frame.origin.x + (frame.size.width - natural.width) / 2.0 + pan_x,
            frame.origin.y + (frame.size.height - natural.height) / 2.0 + pan_y,
        ),
        natural,
    )
}

/// Whether any pixel of the decoded image is not fully opaque. The scan reads
/// the whole buffer, so the answer is kept for the image being viewed instead
/// of being recomputed every frame.
fn has_transparency(data: &gpui::RenderImage) -> bool {
    thread_local! {
        static LAST: std::cell::Cell<Option<(gpui::ImageId, bool)>> =
            const { std::cell::Cell::new(None) };
    }
    if let Some((id, answer)) = LAST.get()
        && id == data.id
    {
        return answer;
    }
    // Pixels are BGRA, so alpha is every fourth byte.
    let answer = (0..data.frame_count()).any(|frame| {
        data.as_bytes(frame)
            .is_some_and(|bytes| bytes.chunks_exact(4).any(|px| px[3] != 255))
    });
    LAST.set(Some((data.id, answer)));
    answer
}

/// Wheel deltas arrive in lines on some platforms and in pixels on others;
/// both must feel like the same number of notches.
fn zoom_steps(delta: &ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines(lines) | ScrollDelta::Pages(lines) => -lines.y,
        ScrollDelta::Pixels(pixels) => -f32::from(pixels.y) / 40.0,
    }
}

/// The open viewer as its own entity. Zoom and pan change on every wheel tick
/// and mouse move; keeping them here, not in the app, means only this view
/// repaints for them instead of the whole window behind it.
pub struct ImageViewer {
    image: Arc<gpui::Image>,
    state: ImageViewerState,
    on_close: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl ImageViewer {
    pub fn new(
        image: Arc<gpui::Image>,
        on_close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            image,
            state: ImageViewerState::default(),
            on_close: Rc::new(on_close),
        }
    }

    /// Layout style for `Entity::cached`: the modal covers its parent.
    pub fn cached_style() -> gpui::StyleRefinement {
        gpui::StyleRefinement::default().absolute().inset_0()
    }
}

impl Render for ImageViewer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewer = cx.entity().downgrade();
        let on_close = self.on_close.clone();
        ImageViewerModal::new(
            self.image.clone(),
            "Image preview",
            self.state.clone(),
            move |state, _window, cx| {
                if let Some(viewer) = viewer.upgrade() {
                    viewer.update(cx, |this, cx| {
                        this.state = state;
                        cx.notify();
                    });
                }
            },
            move |window, cx| (on_close)(window, cx),
        )
    }
}

#[derive(IntoElement)]
pub struct ImageViewerModal {
    /// Decoded image bytes — gpui renders these directly, unlike a data: URI
    /// string which the img element would try to HTTP-GET.
    image: Arc<gpui::Image>,
    alt: SharedString,
    state: ImageViewerState,
    on_state: Rc<dyn Fn(ImageViewerState, &mut Window, &mut App) + 'static>,
    on_close: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl ImageViewerModal {
    pub fn new(
        image: Arc<gpui::Image>,
        alt: impl Into<SharedString>,
        state: ImageViewerState,
        on_state: impl Fn(ImageViewerState, &mut Window, &mut App) + 'static,
        on_close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            image,
            alt: alt.into(),
            state,
            on_state: Rc::new(on_state),
            on_close: Rc::new(on_close),
        }
    }
}

impl RenderOnce for ImageViewerModal {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        // Resolve the image's logical size up front: an img element does this
        // in its own layout pass, but the canvas below needs it during
        // prepaint. `use_render_image` also registers this view for a repaint
        // once the decode lands, so the first frame may find it missing.
        let logical = self
            .image
            .clone()
            .use_render_image(window, cx)
            .map(|data| data.size(0))
            .map(|s| {
                let factor = window.scale_factor();
                size(
                    px(s.width.0 as f32 / factor),
                    px(s.height.0 as f32 / factor),
                )
            })
            .unwrap_or_else(|| size(px(1.0), px(1.0)));

        let state = self.state.clone();
        let on_state = self.on_state.clone();
        let on_close = self.on_close.clone();
        let image = self.image.clone();

        // Where the image painted, so a click can tell "on the picture" from
        // "on the backdrop". Only the paint pass knows the rect.
        let placed: std::rc::Rc<std::cell::RefCell<Option<Bounds<Pixels>>>> =
            std::rc::Rc::new(std::cell::RefCell::new(None));
        let placed_for_paint = placed.clone();
        let paint_state = state.clone();
        let surface = canvas(
            move |bounds: Bounds<Pixels>, _window, _cx| {
                let padded = size(
                    (bounds.size.width - px(96.0)).max(px(1.0)),
                    (bounds.size.height - px(96.0)).max(px(1.0)),
                );
                let fit = fit_scale(padded, logical);
                let zoom = paint_state.effective_zoom(fit);
                let rect = image_bounds(bounds, logical, fit, zoom, paint_state.pan);
                *placed_for_paint.borrow_mut() = Some(rect);
                rect
            },
            move |bounds: Bounds<Pixels>,
                  rect: Bounds<Pixels>,
                  window: &mut Window,
                  cx: &mut App| {
                // Transparent artwork needs something behind it, so the
                // checkerboard covers the visible portion of the image rect
                // while the rest of the screen stays dark.
                let Some(data) = image.get_render_image(window, cx) else {
                    return;
                };
                // An opaque picture hides the checkerboard completely, and
                // zoomed in it is thousands of quads painted for nothing.
                let visible = rect.intersect(&bounds);
                if has_transparency(&data)
                    && visible.size.width > px(0.0)
                    && visible.size.height > px(0.0)
                {
                    window.paint_quad(gpui::quad(
                        visible,
                        px(4.0),
                        gpui::rgb(0xcccccc),
                        px(0.0),
                        gpui::transparent_black(),
                        gpui::BorderStyle::default(),
                    ));
                    paint_grid(visible, window);
                }
                let radii = px(4.0);
                let _ = window.paint_image(
                    bounds,
                    rect,
                    Corners {
                        top_left: radii,
                        top_right: radii,
                        bottom_right: radii,
                        bottom_left: radii,
                    },
                    data,
                    0,
                    false,
                );
            },
        )
        .absolute()
        .inset_0();

        // The canvas is inset-0 in this surface, so the window viewport minus
        // the 48px gutter is the same frame the paint pass measures.
        let vp = window.viewport_size();
        let padded = size(
            (vp.width - px(96.0)).max(px(1.0)),
            (vp.height - px(96.0)).max(px(1.0)),
        );
        let fit = fit_scale(padded, logical);
        let percent = fit * state.effective_zoom(fit) * 100.0;

        div()
            .id("image-viewer-modal")
            .occlude()
            .absolute()
            .inset_0()
            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.85))
            .flex()
            .items_center()
            .justify_center()
            .cursor_grab()
            .child(surface)
            .on_mouse_down(MouseButton::Left, {
                let state = state.clone();
                let on_state = on_state.clone();
                move |event: &MouseDownEvent, window, cx| {
                    let mut next = state.clone();
                    next.begin_drag(event.position);
                    (on_state)(next, window, cx);
                }
            })
            .on_mouse_move({
                let state = state.clone();
                let on_state = on_state.clone();
                move |event: &MouseMoveEvent, window, cx| {
                    if !event.dragging() {
                        return;
                    }
                    let mut next = state.clone();
                    if next.drag_to(event.position) {
                        (on_state)(next, window, cx);
                    }
                }
            })
            .on_mouse_up(MouseButton::Left, {
                let state = state.clone();
                let on_state = on_state.clone();
                let on_close = on_close.clone();
                let placed = placed;
                move |event: &MouseUpEvent, window, cx| {
                    let mut next = state.clone();
                    let was_click = next.end_drag();
                    cx.stop_propagation();
                    let on_image = placed
                        .borrow()
                        .is_some_and(|rect| rect.contains(&event.position));
                    if event.click_count >= 2 {
                        // Double-click on the picture flips fit / actual size.
                        if on_image {
                            next.toggle_actual_size();
                            (on_state)(next.clone(), window, cx);
                        }
                        return;
                    }
                    if was_click && !on_image {
                        // A click on the backdrop dismisses; a click on the
                        // picture starts a pan, so it must not close anything.
                        (on_close)(window, cx);
                    } else {
                        (on_state)(next, window, cx);
                    }
                }
            })
            .on_scroll({
                let state = state.clone();
                let on_state = on_state.clone();
                move |event: &ScrollEvent, window, cx| {
                    cx.stop_propagation();
                    let steps = zoom_steps(&event.delta);
                    if steps.abs() < f32::EPSILON {
                        return;
                    }
                    let mut next = state.clone();
                    let base = next.effective_zoom(fit);
                    if next.zoom_by(base, STEP.powf(steps)) {
                        (on_state)(next, window, cx);
                    }
                }
            })
            .on_pinch({
                let state = state;
                let on_state = on_state.clone();
                move |event: &PinchEvent, window, cx| {
                    cx.stop_propagation();
                    let mut next = state.clone();
                    let base = next.effective_zoom(fit);
                    if next.zoom_by(base, 1.0 + event.delta) {
                        (on_state)(next, window, cx);
                    }
                }
            })
            .child(
                div()
                    .absolute()
                    .top(px(20.0))
                    .right(px(20.0))
                    .id("image-viewer-close")
                    .size(px(32.0))
                    .rounded_full()
                    .bg(gpui::hsla(0.0, 0.0, 0.0, 0.6))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(gpui::hsla(0.0, 0.0, 0.0, 0.85)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click({
                        let on_close = on_close.clone();
                        move |_, window, cx| {
                            cx.stop_propagation();
                            (on_close)(window, cx);
                        }
                    })
                    .child(app_icon(IconName::X, 14.0, theme.text)),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(16.0))
                    .left(px(0.0))
                    .right(px(0.0))
                    .flex()
                    .justify_center()
                    .text_size(px(11.0))
                    .text_color(gpui::rgb(0xbbbbbb))
                    .child(SharedString::from(format!(
                        "{}  •  {:.0}%  •  scroll to zoom, drag to pan, double-click for actual size",
                        self.alt, percent
                    ))),
            )
    }
}
