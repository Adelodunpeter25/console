//! Transparency checkerboard backdrop for image previews.
//!
//! Rasterized SVGs (and transparent PNGs) composite onto a transparent
//! pixmap, so dark artwork vanishes against dark surfaces in dark mode.
//! Painting the standard light checkerboard behind the image keeps every
//! pixel visible in both themes, and also communicates transparency to the
//! viewer — the same treatment Figma, Photoshop, and GitHub use.
//!
//! The grid is theme-independent (fixed light cells) by design: a
//! theme-derived backdrop just moves the invisibility problem to the other
//! theme. Opaque images cover the grid entirely, so it is safe to render
//! unconditionally with no alpha-channel sniffing.

use zgx::{compose::prelude::*, scene::Color};

/// Checker cell size in pixels.
const CELL: f32 = 12.0;

/// The checkerboard as a canvas: the gray base coat, then only the light
/// cells, halving the draw count. Theme-independent (fixed light cells) by
/// design — the same treatment Figma, Photoshop, and GitHub use. Place it
/// behind an image in an absolutely positioned, overflowing rounded card.
pub fn transparency_grid() -> View {
    canvas(move |(width, height)| paint_grid(width, height))
        .absolute()
        .top(0.)
        .left(0.)
        .w_full()
        .h_full()
}

/// Paint the checkerboard into a canvas of `width` x `height`, for callers
/// that own their image's geometry (the zoomable viewer, which centers and
/// scales the image itself rather than laying it out).
pub fn paint_grid(width: f32, height: f32) -> Canvas {
    let mut surface = Canvas::new();
    if width <= 0.0 || height <= 0.0 {
        return surface;
    }
    // Base coat is the gray cell; only the light cells are painted, halving
    // the fill count.
    let light = Color(0xF5, 0xF5, 0xF5, 255);
    surface.fill(
        Path::rectangle(zgx::scene::Rect::new(0., 0., width, height)),
        Color(0xCC, 0xCC, 0xCC, 255),
    );

    let cols = (width / CELL).ceil() as i32;
    let rows = (height / CELL).ceil() as i32;
    for row in 0..rows {
        for col in 0..cols {
            if (row + col) % 2 != 0 {
                continue;
            }
            let x = col as f32 * CELL;
            let y = row as f32 * CELL;
            // Clamp the trailing cells to the bounds so no fill bleeds past
            // the card (parents clip anyway, but a non-clipped ancestor would
            // show the overhang).
            let cell_w = (x + CELL).min(width) - x;
            let cell_h = (y + CELL).min(height) - y;
            if cell_w <= 0.0 || cell_h <= 0.0 {
                continue;
            }
            surface.fill(
                Path::rectangle(zgx::scene::Rect::new(x, y, cell_w, cell_h)),
                light,
            );
        }
    }
    surface
}
