//! The picture card shown above an `[Image N]` chip while the pointer rests on it.

use std::sync::Arc;
use std::time::Duration;

use console_core::ImageAttachment;
use gpui::{
    AnyElement, Context, Entity, InteractiveElement, IntoElement, ParentElement, Styled,
    StyledImage, Window, div, img, px,
};

use crate::primitives::menu::{FloatingSurface, MenuAlign};
use crate::theme::Theme;

/// Pause before the card opens, so a pointer passing over a chip does not
/// flash it. Matches the changed-file chips' diff popover.
pub(crate) const IMAGE_HOVER_DELAY: Duration = Duration::from_millis(300);

/// Which image chip the pointer is on, and whether its card is open yet.
/// One per chip surface (a composer field, a sent bubble); the surface only
/// supplies where its chips are.
#[derive(Default)]
pub(crate) struct ImageChipHover {
    hovered: Option<usize>,
    shown: Option<usize>,
    /// Bumped on every hover change so a superseded delayed open does nothing.
    generation: u64,
    /// The decoded picture for the last card: (number, payload length, image).
    cache: Option<(usize, usize, Arc<gpui::Image>)>,
}

impl ImageChipHover {
    /// The pointer is now on image chip `number` (1-based), or on none. The
    /// card opens after [`IMAGE_HOVER_DELAY`] if the pointer is still there.
    pub fn hover(&mut self, number: Option<usize>, cx: &mut Context<Self>) {
        if self.hovered == number {
            return;
        }
        self.hovered = number;
        self.shown = None;
        self.generation += 1;
        let generation = self.generation;
        cx.notify();
        let Some(number) = number else { return };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(IMAGE_HOVER_DELAY).await;
            let _ = this.update(cx, |s, cx| {
                if s.generation == generation && s.hovered == Some(number) {
                    s.shown = Some(number);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Close the card and forget the hover, for a click or a scroll.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.shown.is_some() || self.hovered.is_some() {
            self.shown = None;
            self.hovered = None;
            self.generation += 1;
            cx.notify();
        }
    }

    /// The open card, anchored to the chip rect `rect_for` finds for the
    /// shown image. `None` while closed or when the image cannot be decoded.
    pub fn card(
        &mut self,
        attachments: &[ImageAttachment],
        rect_for: impl FnOnce(usize) -> Option<gpui::Bounds<gpui::Pixels>>,
        theme: Theme,
    ) -> Option<AnyElement> {
        let number = self.shown?;
        let attachment = attachments.get(number.checked_sub(1)?)?;
        let rect = rect_for(number)?;
        let image = match self
            .cache
            .as_ref()
            .filter(|(n, len, _)| *n == number && *len == attachment.data.len())
        {
            Some((_, _, image)) => image.clone(),
            None => {
                let image = crate::common::attachment_image(attachment)?;
                self.cache = Some((number, attachment.data.len(), image.clone()));
                image
            }
        };
        let dims = crate::common::attachment_dimensions(attachment);
        Some(image_hover_card(image, dims, rect, theme))
    }
}

/// Close `state`'s card when the wheel turns. The transcript scrolls under a
/// still pointer, which sends no move event, so the card would hang over
/// other text.
pub(crate) fn dismiss_on_scroll(window: &mut Window, state: Entity<ImageChipHover>) {
    window.on_mouse_event(move |_: &gpui::ScrollEvent, phase, _window, cx| {
        if phase == gpui::DispatchPhase::Bubble {
            state.update(cx, |s, cx| s.dismiss(cx));
        }
    });
}

/// The card, anchored above `chip`. Callers defer it so it paints over
/// everything, including an expanded inline webview.
pub(crate) fn image_hover_card(
    image: Arc<gpui::Image>,
    dims: Option<(u32, u32)>,
    chip: gpui::Bounds<gpui::Pixels>,
    theme: Theme,
) -> AnyElement {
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
    let picture = match sized {
        Some((w, h)) => div()
            .rounded(px(7.0))
            .overflow_hidden()
            .w(px(w))
            .h(px(h))
            .child(img(image).size_full().object_fit(gpui::ObjectFit::Contain)),
        // Unknown size (a fetched ref): use a fixed box with Contain so the
        // picture is letterboxed rather than cropped.
        None => div()
            .rounded(px(7.0))
            .overflow_hidden()
            .w(px(MAX_W))
            .h(px(MAX_H))
            .child(img(image).size_full().object_fit(gpui::ObjectFit::Contain)),
    };
    let card = div()
        .id("image-chip-hover-card")
        .p(px(4.0))
        .rounded(px(10.0))
        .bg(theme.raised)
        .border_1()
        .border_color(theme.border_strong)
        .shadow_lg()
        .child(picture);
    FloatingSurface::new(
        card.into_any_element(),
        chip,
        MenuAlign::AboveLeft,
        px(6.0),
        px(8.0),
    )
    .into_any_element()
}
