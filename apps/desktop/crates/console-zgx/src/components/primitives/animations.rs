//! Animation curves, interpolation utilities, and animated scrolling helpers.

use std::time::Duration;

/// Default duration for quick, responsive scroll animations.
pub const DEFAULT_SCROLL_DURATION: Duration = Duration::from_millis(180);

/// Interval between animation ticks (~60 fps).
pub const ANIMATION_FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// Cubic ease-out curve: starts quickly and smoothly decelerates to the end.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_out_quad(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(2)
}

pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

pub fn lerp(start: f32, end: f32, t: f32) -> f32 {
    start + (end - start) * t.clamp(0.0, 1.0)
}

/// Compute intermediate scroll state between a start item position and a
/// target item index. GPUI's version carried a `ListOffset` struct and pixel
/// offsets from GPUI list virtualization; zgx scroll surfaces take plain
/// f32 positions, so the pair `(item index, offset within the item)` comes
/// back instead.
pub fn interpolate_list_offset(
    start_item_ix: f32,
    target_item_ix: usize,
    target_offset_in_item: f32,
    progress: f32,
) -> (f32, f32) {
    let progress = ease_out_cubic(progress);
    (
        lerp(start_item_ix, target_item_ix as f32, progress),
        lerp(0.0, target_offset_in_item, progress),
    )
}
