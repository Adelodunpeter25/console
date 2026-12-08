//! Overlay scrollbar for a scrollable surface.
//!
//! The GPUI original painted a single quad from geometry its list already
//! tracked; zgx's scroll views draw the same overlay scroller themselves
//! (hidden at rest, revealed while the content moves, held briefly, then
//! faded out — and wider whenever the pointer is over its track). This
//! module keeps the surface's metrics and timing, and the pure opacity
//! helper.

use std::time::Duration;

use zgx::compose::ScrollbarStyle;

/// Track width, and the thumb's resting and hovered widths inside it.
const TRACK_WIDTH: f32 = 11.0;
const THUMB_WIDTH: f32 = 5.0;
const THUMB_WIDTH_ACTIVE: f32 = 8.0;
const THUMB_MIN_HEIGHT: f32 = 28.0;
const TRACK_INSET: f32 = 2.0;

/// How long the bar stays at full strength after the last scroll, and how long
/// it then takes to fade out. Tuned to feel like AppKit's overlay scrollers.
const HOLD: Duration = Duration::from_millis(900);
const FADE: Duration = Duration::from_millis(350);

/// Overlay opacity: solid while hovered or dragging, otherwise held briefly
/// after a scroll and then faded out. Pure, so the timing is testable.
pub fn scrollbar_opacity(since_scroll: Option<Duration>, hovered: bool, grabbed: bool) -> f32 {
    if hovered || grabbed {
        return 1.0;
    }
    let Some(elapsed) = since_scroll else {
        return 0.0;
    };
    if elapsed < HOLD {
        return 1.0;
    }
    let fading = (elapsed - HOLD).as_secs_f32() / FADE.as_secs_f32();
    (1.0 - fading).clamp(0.0, 1.0)
}

/// The GPUI port painted the overlay itself from a `ScrollbarState` with raw
/// mouse events; zgx's `View::scrollbar` already gives the same behaviour
/// (hidden at rest, held, faded, widened under the pointer), so the port
/// carries the GPUI surface's metrics into a [`ScrollbarStyle`] instead.
pub fn overlay_scrollbar_style() -> ScrollbarStyle {
    ScrollbarStyle {
        platform: Some(false),
        strip: Some(TRACK_WIDTH),
        thickness: Some(THUMB_WIDTH),
        active_thickness: Some(THUMB_WIDTH_ACTIVE),
        min_thumb: Some(THUMB_MIN_HEIGHT),
        side: Some(TRACK_INSET),
        linger: Some(HOLD),
        fade: Some(FADE),
        fade_in: Some(false),
        ..ScrollbarStyle::default()
    }
}
