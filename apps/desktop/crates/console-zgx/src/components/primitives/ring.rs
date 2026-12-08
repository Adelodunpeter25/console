//! A donut glyph: an optional faint track ring with coloured arcs drawn over
//! it, clockwise from 12 o'clock. Shared by the usage gauge (one arc) and the
//! changed-files pill (added / removed split).

use zgx::{compose::prelude::*, scene::Color};

/// One arc of the ring. start and len are fractions of the full circle, with
/// 0.0 at 12 o'clock.
#[derive(Clone, Copy, Debug)]
pub struct RingArc {
    pub start: f32,
    pub len: f32,
    pub color: Color,
}

/// An arc this long is drawn as a closed circle, which an arc segment cannot
/// express with a single sweep.
const FULL_CIRCLE: f32 = 0.999;

/// Split a circle between parts sized by weights. Returns one (start, len)
/// pair per weight, in order. Zero weights get (0.0, 0.0). With two or more
/// non-zero parts, a gap separates them and every part keeps at least min, so
/// a tiny share stays visible. A single part fills the whole circle.
pub fn split_arcs(weights: &[f32], gap: f32, min: f32) -> Vec<(f32, f32)> {
    let live = weights.iter().filter(|weight| **weight > 0.0).count();
    let mut arcs = vec![(0.0, 0.0); weights.len()];
    match live {
        0 => return arcs,
        1 => {
            if let Some(index) = weights.iter().position(|weight| *weight > 0.0) {
                arcs[index] = (0.0, 1.0);
            }
            return arcs;
        }
        _ => {}
    }

    let total: f32 = weights.iter().filter(|weight| **weight > 0.0).sum();
    let usable = 1.0 - gap * live as f32;
    let lens: Vec<f32> = weights
        .iter()
        .map(|weight| {
            if *weight > 0.0 {
                (weight / total * usable).max(min)
            } else {
                0.0
            }
        })
        .collect();
    let scale = usable / lens.iter().sum::<f32>();

    let mut cursor = gap / 2.0;
    for (index, len) in lens.iter().enumerate() {
        if *len > 0.0 {
            let len = len * scale;
            arcs[index] = (cursor, len);
            cursor += len + gap;
        }
    }
    arcs
}

/// A size x size ring with the given stroke. The track, when given, is a full
/// circle painted under the arcs.
pub fn ring_chart(size: f32, stroke: f32, track: Option<Color>, arcs: Vec<RingArc>) -> View {
    canvas(move |(width, height)| {
        let mut surface = Canvas::new();
        let center = Point::new(width / 2.0, height / 2.0);
        let radius = (size - stroke) / 2.0;
        let style = || Stroke {
            width: stroke,
            ..Stroke::default()
        };
        let full_circle = |surface: &mut Canvas, color: Color| {
            let mut builder = Path::builder();
            builder.arc(center, radius, 0.0, std::f32::consts::TAU);
            if let Ok(path) = builder.build() {
                surface.stroke(path, color, style());
            }
        };

        if let Some(track) = track {
            full_circle(&mut surface, track);
        }

        for arc in &arcs {
            let len = arc.len.clamp(0.0, 1.0);
            if len <= 0.0 {
                continue;
            }
            if len >= FULL_CIRCLE {
                full_circle(&mut surface, arc.color);
            } else {
                let from = -std::f32::consts::FRAC_PI_2 + arc.start * std::f32::consts::TAU;
                let mut builder = Path::builder();
                builder.arc(center, radius, from, len * std::f32::consts::TAU);
                if let Ok(path) = builder.build() {
                    surface.stroke(path, arc.color, style());
                }
            }
        }
        surface
    })
    .w(size)
    .h(size)
    .shrink_0()
}
