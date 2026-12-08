use super::*;

/// Zoom floor and ceiling, relative to fit-to-window (1.0).
pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 8.0;
/// What one wheel notch or pinch step multiplies the zoom by.
pub const VIEWER_STEP: f32 = 1.12;

/// Zoom and pan for one open viewer. Reset every time a new image opens.
/// The GPUI version also tracked the live drag gesture; zgx has no mouse-move
/// stream here, so the drag half is a seam — callers drive `zoom_by` and
/// `toggle_actual_size` and keep `pan` themselves via [`ImageViewerState::pan`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImageViewerState {
    /// Zoom relative to fit-to-window.
    pub zoom: f32,
    /// "Actual size" mode: zoom to one image pixel per logical point.
    pub actual_size: bool,
    /// Pan offset while zoomed in.
    pub pan: (f32, f32),
}

impl ImageViewerState {
    pub fn new() -> Self {
        Self::default()
    }

    /// The zoom this state asks for, given how much the image had to shrink
    /// to fit the window.
    pub fn effective_zoom(&self, fit: f32) -> f32 {
        if !self.actual_size {
            return self.zoom;
        }
        if fit <= 0.0 {
            return 1.0;
        }
        (1.0 / fit).clamp(MIN_ZOOM, MAX_ZOOM)
    }

    /// Multiply the zoom, keeping it inside the allowed range. `base` is the
    /// effective zoom in force. Returns whether anything changed.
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
        // Collapsing back to fit should recenter rather than keep an offset.
        if next <= 1.0 {
            self.pan = (0.0, 0.0);
        }
        true
    }

    /// Jump between fit-to-window and actual size, the double-click gesture.
    pub fn toggle_actual_size(&mut self) {
        let zoomed_in = self.actual_size || self.zoom > 1.0 + f32::EPSILON;
        self.actual_size = !zoomed_in;
        self.zoom = 1.0;
        self.pan = (0.0, 0.0);
    }

    /// Pan while zoomed in, clamped by the caller to the overflow slack.
    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        self.pan = (self.pan.0 + dx, self.pan.1 + dy);
    }
}

/// The scale that fits an image inside a frame without ever enlarging it, so
/// an image smaller than the window opens at its own size instead of
/// stretched. Ported arithmetic-for-arithmetic from the GPUI original.
pub fn fit_scale(frame: (f32, f32), image: (f32, f32)) -> f32 {
    if image.0 <= 0.0 || image.1 <= 0.0 {
        return 1.0;
    }
    (frame.0 / image.0).min(frame.1 / image.1).min(1.0)
}

/// Where the image paints: centered in the frame, scaled by `fit * zoom`,
/// then panned. The pan is clamped per axis so the image can never be dragged
/// out of reach: an axis that still fits stays centered, and an axis that
/// overflows stops at its own edge.
pub fn image_bounds(
    frame: (f32, f32),
    image: (f32, f32),
    fit: f32,
    zoom: f32,
    pan: (f32, f32),
) -> (f32, f32, f32, f32) {
    let scale = fit * zoom;
    let natural = (image.0 * scale, image.1 * scale);
    let slack_x = (natural.0 - frame.0) / 2.0;
    let slack_y = (natural.1 - frame.1) / 2.0;
    let pan_x = if slack_x > 0.0 {
        pan.0.clamp(-slack_x, slack_x)
    } else {
        0.0
    };
    let pan_y = if slack_y > 0.0 {
        pan.1.clamp(-slack_y, slack_y)
    } else {
        0.0
    };
    (
        (frame.0 - natural.0) / 2.0 + pan_x,
        (frame.1 - natural.1) / 2.0 + pan_y,
        natural.0,
        natural.1,
    )
}

/// Fullscreen image viewer: a scrim with the image painted by a canvas —
/// checkerboard under transparent artwork, fit-to-window by default. Wheel
/// zoom and drag pan are GPUI window events with no zgx counterpart; the
/// owner drives [`ImageViewerState`] and repaints through its own input path.
pub struct ImageViewerModal {
    image: Arc<zgx::image::ImageData>,
    alt: String,
    state: Signal<ImageViewerState>,
    on_close: Option<Action>,
}

impl ImageViewerModal {
    pub fn new(
        image: Arc<zgx::image::ImageData>,
        alt: impl Into<String>,
        state: Signal<ImageViewerState>,
        on_close: impl Fn() + 'static,
    ) -> Self {
        Self {
            image,
            alt: alt.into(),
            state,
            on_close: Some(Rc::new(on_close)),
        }
    }

    pub fn view(&self) -> View {
        let state = self.state.clone();
        let image = self.image.clone();
        let alt = self.alt.clone();
        let on_close = self.on_close.clone().unwrap_or_else(|| Rc::new(|| {}));
        let painted_state = state.clone();
        column()
            .id("image-viewer-modal")
            .w_full()
            .h_full()
            .grow()
            .bg(rgba(0x000000D9))
            .items_center()
            .justify_center()
            .child(canvas(move |(width, height)| {
                let mut canvas = zgx::canvas::Canvas::new();
                let state = painted_state.get();
                let logical = (image.width() as f32, image.height() as f32);
                let padded = ((width - 96.).max(1.), (height - 96.).max(1.));
                let fit = fit_scale(padded, logical);
                let zoom = state.effective_zoom(fit);
                let (x, y, w, h) = image_bounds((width, height), logical, fit, zoom, state.pan);
                // Checkerboard behind the visible image rect, so
                // transparent artwork has something behind it.
                let tile = 8.;
                let mut y0 = y.max(0.);
                while y0 < (y + h).min(height) {
                    let mut x0 = x.max(0.);
                    while x0 < (x + w).min(width) {
                        let light = ((x0 / tile) as i64 + (y0 / tile) as i64) % 2 == 0;
                        let color = if light { rgb(0xcccccc) } else { rgb(0xf2f2f2) };
                        canvas.fill(
                            zgx::canvas::Path::rectangle(zgx::scene::Rect::new(
                                x0,
                                y0,
                                tile.min((x + w).min(width) - x0),
                                tile.min((y + h).min(height) - y0),
                            )),
                            color,
                        );
                        x0 += tile;
                    }
                    y0 += tile;
                }
                let image_rect = zgx::scene::Rect::new(x, y, w, h);
                canvas.image(
                    image.clone(),
                    image_rect,
                    zgx::style::ObjectFit::Fill,
                    4.,
                    1.,
                );
                canvas
            }))
            .child(
                row()
                    .id("image-viewer-hint")
                    .absolute()
                    .left(0.)
                    .bottom(16.)
                    .w_full()
                    .justify_center()
                    .text_size(11.)
                    .text_color(rgb(0xbbbbbb))
                    .child(text(format!(
                        "{}  •  scroll to zoom, drag to pan, double-click for actual size",
                        alt
                    ))),
            )
            .child(
                row()
                    .id("image-viewer-close-button")
                    .absolute()
                    .right(20.)
                    .top(20.)
                    .w(32.)
                    .h(32.)
                    .items_center()
                    .justify_center()
                    .rounded(999.)
                    .bg(rgba(0x00000099))
                    .hover(|v| v.bg(rgba(0x000000D9)))
                    .cursor(Cursor::Pointer)
                    .on_click(move || on_close())
                    .text_color(token("console.text"))
                    .child(app_icon(IconName::X, 14.)),
            )
    }
}
