use super::*;

/// Pause before the card opens, so a pointer passing over a chip does not
/// flash it.
pub const IMAGE_HOVER_DELAY_MS: u64 = 300;

/// Which image chip the pointer is on, and whether its card is open yet. One
/// per chip surface; the surface only supplies where its chips are. The GPUI
/// version owned an entity with a delayed open task; here the state is plain
/// and the caller drives the delayed open with its own timer.
#[derive(Default)]
pub struct ImageChipHover {
    hovered: Option<usize>,
    shown: Option<usize>,
    /// Bumped on every hover change so a superseded delayed open does nothing.
    generation: u64,
}

impl ImageChipHover {
    /// The pointer is now on image chip `number` (1-based), or on none. The
    /// caller should call [`ImageChipHover::commit_hover`] after the delay if
    /// the pointer is still there.
    pub fn hover(&mut self, number: Option<usize>) {
        if self.hovered == number {
            return;
        }
        self.hovered = number;
        self.shown = None;
        self.generation += 1;
    }

    /// Open the card if the hover recorded by the last [`hover`] is still the
    /// active one — the delayed half of the open gesture.
    pub fn commit_hover(&mut self, number: Option<usize>, generation: u64) {
        if self.generation == generation && self.hovered == number {
            self.shown = number;
        }
    }

    /// Close the card and forget the hover, for a click or a scroll.
    pub fn dismiss(&mut self) {
        if self.shown.is_some() || self.hovered.is_some() {
            self.shown = None;
            self.hovered = None;
            self.generation += 1;
        }
    }

    pub fn shown(&self) -> Option<usize> {
        self.shown
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// The hover card: a rounded tile sized to the picture's aspect ratio. The
/// GPUI version anchored it with `FloatingSurface`; the zgx caller places the
/// returned view in its own overlay.
pub fn image_hover_card(image: Arc<zgx::image::ImageData>, dims: Option<(u32, u32)>) -> View {
    const MAX_W: f32 = 320.0;
    const MAX_H: f32 = 240.0;
    // Size the tile to the picture's aspect ratio so the card border hugs the
    // image. `max_w`/`max_h` alone leave the layout box shorter than the
    // painted image, which `overflow_hidden` then crops.
    let sized = dims.and_then(|(w, h)| {
        if w == 0 || h == 0 {
            return None;
        }
        let (lw, lh) = (w as f32, h as f32);
        let scale = (MAX_W / lw).min(MAX_H / lh).min(1.0);
        Some((lw * scale, lh * scale))
    });
    let (w, h) = sized.unwrap_or((MAX_W, MAX_H));
    row()
        .id("image-chip-hover-card")
        .p(4.)
        .rounded(10.)
        .bg(token("console.raised"))
        .border(1.)
        .border_color(token("console.border"))
        .child(
            div()
                .rounded(7.)
                .overflow_hidden()
                .w(w)
                .h(h)
                .child(zgx::compose::image("image-chip", image.clone()).object_contain()),
        )
}
