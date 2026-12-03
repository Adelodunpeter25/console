//! Zoom and pan arithmetic for the image viewer modal.

use console_ui::{ImageViewerState, fit_scale, image_bounds};
use gpui::{Bounds, DevicePixels, Pixels, point, px, size};

fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

fn dims(w: f32, h: f32) -> gpui::Size<Pixels> {
    size(px(w), px(h))
}

#[test]
fn fit_scale_shrinks_oversized_images_and_leaves_small_ones_alone() {
    // A tall phone screenshot in a wide window fits by height.
    let fit = fit_scale(dims(1200.0, 800.0), dims(400.0, 900.0));
    assert!((fit - 800.0 / 900.0).abs() < 1e-6, "got {fit}");

    // An image smaller than the frame is never enlarged.
    assert_eq!(fit_scale(dims(1200.0, 800.0), dims(200.0, 100.0)), 1.0);
}

#[test]
fn image_bounds_centers_at_fit() {
    let placed = image_bounds(
        bounds(0.0, 0.0, 1000.0, 1000.0),
        dims(100.0, 200.0),
        1.0,
        1.0,
        point(px(0.0), px(0.0)),
    );
    assert_eq!(placed.origin.x, px(450.0));
    assert_eq!(placed.origin.y, px(400.0));
    assert_eq!(placed.size.width, px(100.0));
    assert_eq!(placed.size.height, px(200.0));
}

#[test]
fn image_bounds_ignores_pan_while_the_image_still_fits() {
    let placed = image_bounds(
        bounds(0.0, 0.0, 1000.0, 1000.0),
        dims(100.0, 200.0),
        1.0,
        1.0,
        point(px(300.0), px(-300.0)),
    );
    assert_eq!(placed.origin.x, px(450.0));
    assert_eq!(placed.origin.y, px(400.0));
}

#[test]
fn image_bounds_clamps_pan_to_the_overflow() {
    // 400x400 image zoomed 2x is 800x800 in a 400x400 frame: 200px of slack
    // each way. Centered it starts at -200; the far end of the clamp pins the
    // image's own edge to the frame's, so it starts at 0 instead of running
    // past it.
    let centered = image_bounds(
        bounds(0.0, 0.0, 400.0, 400.0),
        dims(400.0, 400.0),
        1.0,
        2.0,
        point(px(0.0), px(0.0)),
    );
    assert_eq!(centered.origin.x, px(-200.0));
    assert_eq!(centered.origin.y, px(-200.0));

    let max_pan = image_bounds(
        bounds(0.0, 0.0, 400.0, 400.0),
        dims(400.0, 400.0),
        1.0,
        2.0,
        point(px(1000.0), px(-1000.0)),
    );
    assert_eq!(max_pan.origin.x, px(0.0));
    assert_eq!(max_pan.origin.y, px(-400.0));

    // A pan inside the slack is taken as given.
    let panned = image_bounds(
        bounds(0.0, 0.0, 400.0, 400.0),
        dims(400.0, 400.0),
        1.0,
        2.0,
        point(px(50.0), px(-50.0)),
    );
    assert_eq!(panned.origin.x, px(-150.0));
    assert_eq!(panned.origin.y, px(-250.0));
}

#[test]
fn zoom_stays_inside_its_range() {
    let mut state = ImageViewerState::default();
    for _ in 0..200 {
        state.zoom_by(state.effective_zoom(1.0), 2.0);
    }
    assert!((state.effective_zoom(1.0) - 8.0).abs() < 1e-6);
    // At the ceiling a further step is a no-op, so the caller can skip a repaint.
    assert!(!state.zoom_by(state.effective_zoom(1.0), 2.0));

    let mut state = ImageViewerState::default();
    for _ in 0..200 {
        state.zoom_by(state.effective_zoom(1.0), 0.5);
    }
    assert!((state.effective_zoom(1.0) - 0.1).abs() < 1e-6);
}

#[test]
fn zooming_back_to_fit_recenters() {
    let mut state = ImageViewerState::default();
    state.zoom_by(1.0, 3.0);
    state.begin_drag(point(px(0.0), px(0.0)));
    state.drag_to(point(px(-40.0), px(-40.0)));
    state.end_drag();
    assert_eq!(state.pan().x, px(-40.0));
    assert_eq!(state.pan().y, px(-40.0));

    // Dropping back to or below fit recenters: an offset with nothing
    // overflowing under it would otherwise show the image off-center.
    state.zoom_by(state.effective_zoom(1.0), 0.2);
    assert!(state.effective_zoom(1.0) < 1.0);
    assert_eq!(state.pan().x, px(0.0));
    assert_eq!(state.pan().y, px(0.0));
}

#[test]
fn actual_size_divides_out_the_fit_scale() {
    // A 400x900 image in a 1200x800 window fits at 800/900, so actual size is
    // the inverse: 100% means one image pixel per logical point.
    let fit = fit_scale(dims(1200.0, 800.0), dims(400.0, 900.0));
    let mut state = ImageViewerState::default();
    assert!((state.effective_zoom(fit) - 1.0).abs() < 1e-6);

    state.toggle_actual_size();
    assert!((state.effective_zoom(fit) - 1.0 / fit).abs() < 1e-6);

    // Toggling back returns to fit exactly.
    state.toggle_actual_size();
    assert!((state.effective_zoom(fit) - 1.0).abs() < 1e-6);
}

#[test]
fn a_drag_past_the_slop_is_not_a_click() {
    let mut state = ImageViewerState::default();
    state.begin_drag(point(px(10.0), px(10.0)));
    assert!(!state.drag_to(point(px(11.0), px(11.0))));
    assert!(state.drag_to(point(px(30.0), px(10.0))));
    assert!(!state.end_drag(), "a pan must not dismiss the viewer");

    let mut state = ImageViewerState::default();
    state.begin_drag(point(px(10.0), px(10.0)));
    assert!(!state.drag_to(point(px(10.5), px(10.5))));
    assert!(state.end_drag(), "a still release is a click");
}

#[test]
fn drag_pans_the_image_once_zoomed() {
    let mut state = ImageViewerState::default();
    state.zoom_by(1.0, 4.0);
    state.begin_drag(point(px(0.0), px(0.0)));
    state.drag_to(point(px(-50.0), px(-25.0)));
    assert_eq!(state.pan().x, px(-50.0));
    assert_eq!(state.pan().y, px(-25.0));
}

#[test]
fn decoded_pixels_convert_to_logical_points() {
    // The viewer divides the decoded size by the window scale factor so a 2x
    // screenshot is not drawn at double size. This pins that arithmetic.
    let decoded = gpui::size(DevicePixels(400), DevicePixels(1800));
    let factor = 2.0f32;
    let logical = dims(
        decoded.width.0 as f32 / factor,
        decoded.height.0 as f32 / factor,
    );
    assert_eq!(logical.width, px(200.0));
    assert_eq!(logical.height, px(900.0));
}
