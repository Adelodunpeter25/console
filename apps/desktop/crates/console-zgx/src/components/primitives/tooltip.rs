//! The tooltip surface.
//!
//! The tooltip *behaviour* — hover timing, placement, dismissal — belongs to
//! zgx's `View::tooltip`, which asks only for content. This module builds
//! that content in the app's own look.

use zgx::compose::{Placement, PlacementEdge as Edge, PlacementSide as Side, Tooltip};

/// A single-line hint, shown above the view by zgx's own tooltip behaviour
/// (hover timing, placement, dismissal are `View::tooltip`'s, as GPUI's were).
///
/// Shorthand for the overwhelmingly common case: `.tooltip(tooltip_card("Copy message"))`.
pub fn tooltip_card(label: impl Into<String>) -> Tooltip {
    Tooltip::from(label.into()).placement(Placement {
        side: Side::Top,
        align: Edge::Center,
        offset: 6.,
    })
}
