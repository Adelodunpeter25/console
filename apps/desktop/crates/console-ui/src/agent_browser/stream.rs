//! Paints an agent browser tab's live frames with GPUI itself, so the picture
//! layers, clips and drags like any other element on every platform.

use std::sync::Arc;
use std::time::{Duration, Instant};

use console_core::{BrowserStreamStatus, ConsoleClient};
use gpui::{
    Context, IntoElement, ParentElement, Render, RenderImage, Styled, StyledImage, Task, Window,
    div, img, prelude::FluentBuilder, px,
};

use crate::theme::Theme;

/// How long a new frame may go undrawn before the surface counts as hidden.
const HIDDEN_AFTER: Duration = Duration::from_secs(3);

/// One tab's live picture. It connects when first drawn and disconnects by
/// itself once it is no longer drawn, so a hidden pane costs nothing.
pub struct BrowserStreamView {
    client: ConsoleClient,
    session_id: String,
    tab_id: Option<String>,
    frame_interval: Duration,
    /// How wide a picture to ask for, `None` for the full size.
    picture_width: Option<u32>,
    status: BrowserStreamStatus,
    image: Option<Arc<RenderImage>>,
    /// When the oldest frame still waiting to be drawn arrived.
    undrawn_since: Option<Instant>,
    running: bool,
    pump: Option<Task<()>>,
}

impl BrowserStreamView {
    pub fn new(
        client: ConsoleClient,
        session_id: String,
        frame_interval: Duration,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|this, cx| {
            if let Some(image) = this.image.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self {
            client,
            session_id,
            tab_id: None,
            frame_interval,
            picture_width: None,
            status: BrowserStreamStatus::Connecting,
            image: None,
            undrawn_since: None,
            running: false,
            pump: None,
        }
    }

    pub fn set_client(&mut self, client: ConsoleClient) {
        self.client = client;
    }

    pub fn status(&self) -> BrowserStreamStatus {
        self.status
    }

    pub fn set_tab(&mut self, tab_id: Option<String>, cx: &mut Context<Self>) {
        if self.tab_id == tab_id {
            return;
        }
        self.tab_id = tab_id;
        self.pump = None;
        self.running = false;
        self.status = BrowserStreamStatus::Connecting;
        if let Some(image) = self.image.take() {
            cx.defer(move |cx| cx.drop_image(image, None));
        }
        cx.notify();
    }

    /// Reconnects at the new size on the next draw, keeping the picture up.
    pub fn set_picture_width(&mut self, width: Option<u32>, cx: &mut Context<Self>) {
        if self.picture_width == width {
            return;
        }
        self.picture_width = width;
        self.pump = None;
        self.running = false;
        cx.notify();
    }

    fn ensure_running(&mut self, cx: &mut Context<Self>) {
        let Some(tab_id) = self.tab_id.as_deref().filter(|_| !self.running) else {
            return;
        };
        self.running = true;
        let mut updates =
            self.client
                .sessions
                .watch_browser(&self.session_id, tab_id, self.picture_width);
        let interval = self.frame_interval;
        self.pump = Some(cx.spawn(async move |this, cx| {
            let mut shown: Option<Arc<Vec<u8>>> = None;
            while updates.changed().await.is_ok() {
                let state = updates.borrow_and_update().clone();
                let fresh = state.frame.filter(|frame| {
                    !shown
                        .as_ref()
                        .is_some_and(|shown| Arc::ptr_eq(shown, frame))
                });
                let image = match fresh.clone() {
                    Some(frame) => {
                        cx.background_executor()
                            .spawn(async move { decode(&frame) })
                            .await
                    }
                    None => None,
                };
                if fresh.is_some() {
                    shown = fresh;
                }
                let keep_going = this.update(cx, |this, cx| this.apply(state.status, image, cx));
                if !keep_going.unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(interval).await;
            }
        }));
    }

    /// Returns false when nobody is looking and the stream should end; the
    /// next draw starts it again.
    fn apply(
        &mut self,
        status: BrowserStreamStatus,
        image: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .undrawn_since
            .is_some_and(|since| since.elapsed() > HIDDEN_AFTER)
        {
            self.running = false;
            return false;
        }
        let changed = image.is_some() || self.status != status;
        self.status = status;
        if let Some(image) = image
            && let Some(old) = self.image.replace(image)
        {
            cx.drop_image(old, None);
        }
        if changed {
            self.undrawn_since.get_or_insert_with(Instant::now);
            cx.notify();
        }
        true
    }
}

fn decode(jpeg: &[u8]) -> Option<Arc<RenderImage>> {
    let mut pixels = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .into_rgba8();
    // GPUI textures are BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

impl Render for BrowserStreamView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.undrawn_since = None;
        self.ensure_running(cx);
        let theme = Theme::current(cx);
        let waiting = match self.status {
            BrowserStreamStatus::Connecting => Some("Connecting to browser…"),
            BrowserStreamStatus::Disconnected => Some("Reconnecting to browser…"),
            BrowserStreamStatus::Streaming => None,
        };
        div()
            .size_full()
            .relative()
            .bg(theme.canvas)
            .when_some(self.image.clone(), |el, image| {
                el.child(img(image).size_full().object_fit(gpui::ObjectFit::Contain))
            })
            .when_some(waiting.filter(|_| self.image.is_none()), |el, text| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .text_color(theme.text_tertiary)
                        .child(text),
                )
            })
    }
}
