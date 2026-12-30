//! Paints an agent browser tab's live frames with GPUI itself, so the picture
//! layers, clips and drags like any other element on every platform.

use std::sync::Arc;
use std::time::{Duration, Instant};

use console_core::{BrowserControl, BrowserStreamStatus, BrowserWatch, ConsoleClient};
use gpui::{
    Bounds, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    KeyUpEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Render, RenderImage, ScrollEvent, Styled, StyledImage, Task, Window,
    canvas, div, img, prelude::FluentBuilder, px,
};
use tokio::sync::mpsc::UnboundedSender;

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
    /// Names this viewer to the server, so control survives a reconnect.
    viewer: String,
    control: BrowserControl,
    /// The last thing the server refused, until the next change of control.
    error: Option<String>,
    /// Why the connection last failed, shown while the picture is down.
    connect_error: Option<String>,
    input: Option<UnboundedSender<String>>,
    /// The picture as drawn, to turn a click into a place on the page.
    picture: Bounds<Pixels>,
    /// The picture's own size, since it is fitted inside the pane.
    picture_size: Option<(f32, f32)>,
    focus: FocusHandle,
    held: Option<MouseButton>,
    /// A take or hand back is sent and the server has not answered yet.
    pending: bool,
}

impl BrowserStreamView {
    pub fn new(
        client: ConsoleClient,
        session_id: String,
        frame_interval: Duration,
        cx: &mut Context<Self>,
    ) -> Self {
        // Giving control back belongs to every way this view can end.
        cx.on_release(|this, _| this.release_quietly()).detach();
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
            viewer: format!("desktop-{:x}", std::process::id() as u64 ^ now_nanos()),
            control: BrowserControl::Agent,
            error: None,
            connect_error: None,
            input: None,
            picture: Bounds::default(),
            picture_size: None,
            focus: cx.focus_handle(),
            held: None,
            pending: false,
        }
    }

    pub fn control(&self) -> BrowserControl {
        self.control
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Why the picture cannot be reached, when it cannot.
    pub fn connect_error(&self) -> Option<&str> {
        self.connect_error.as_deref()
    }

    pub fn pending(&self) -> bool {
        self.pending
    }

    /// Shows the wait until the server answers, and gives up showing it if it never does.
    fn wait_for_answer(&mut self, cx: &mut Context<Self>) {
        self.pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |this, cx| {
                if this.pending {
                    this.pending = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn take_control(&mut self, cx: &mut Context<Self>) {
        self.send(serde_json::json!({"type": "take"}));
        self.wait_for_answer(cx);
    }

    /// Gives the browser back and wakes the agent if it is waiting for the user.
    pub fn hand_back(&mut self, cx: &mut Context<Self>) {
        self.send(serde_json::json!({"type": "handback"}));
        self.held = None;
        self.wait_for_answer(cx);
    }

    /// Back, forward, reload, or go to an address.
    pub fn navigate(&self, kind: &str, address: &str) {
        self.send(serde_json::json!({"type": "nav", "kind": kind, "text": address}));
    }

    fn release_quietly(&mut self) {
        if self.control == BrowserControl::You {
            self.send(serde_json::json!({"type": "release"}));
        }
    }

    fn send(&self, message: serde_json::Value) {
        if let Some(input) = &self.input {
            let _ = input.send(message.to_string());
        }
    }

    /// A place on the page as fractions of the picture, or None outside it.
    fn at(&self, position: gpui::Point<Pixels>) -> Option<(f32, f32)> {
        let (width, height) = self.picture_size?;
        let pane = self.picture;
        let (pane_w, pane_h) = (f32::from(pane.size.width), f32::from(pane.size.height));
        if width <= 0.0 || height <= 0.0 || pane_w <= 0.0 || pane_h <= 0.0 {
            return None;
        }
        // The picture is fitted inside the pane, centred.
        let scale = (pane_w / width).min(pane_h / height);
        let (shown_w, shown_h) = (width * scale, height * scale);
        let left = f32::from(pane.origin.x) + (pane_w - shown_w) / 2.0;
        let top = f32::from(pane.origin.y) + (pane_h - shown_h) / 2.0;
        let x = (f32::from(position.x) - left) / shown_w;
        let y = (f32::from(position.y) - top) / shown_h;
        ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some((x, y))
    }

    fn mouse(
        &mut self,
        kind: &str,
        event_position: gpui::Point<Pixels>,
        button: Option<MouseButton>,
        clicks: usize,
        modifiers: Modifiers,
    ) {
        let Some((x, y)) = self.at(event_position) else {
            return;
        };
        let mut message = serde_json::json!({
            "type": "mouse", "kind": kind, "x": x, "y": y,
            "clicks": clicks, "modifiers": modifier_bits(modifiers),
        });
        if let Some(name) = button.and_then(button_name) {
            message["button"] = name.into();
        }
        self.send(message);
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.control != BrowserControl::You {
            return;
        }
        window.focus(&self.focus, cx);
        self.held = Some(event.button);
        self.mouse(
            "down",
            event.position,
            Some(event.button),
            event.click_count,
            event.modifiers,
        );
    }

    fn released(&mut self, event: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if self.control != BrowserControl::You {
            return;
        }
        self.held = None;
        self.mouse(
            "up",
            event.position,
            Some(event.button),
            event.click_count,
            event.modifiers,
        );
    }

    fn moved(&mut self, event: &MouseMoveEvent) {
        if self.control != BrowserControl::You {
            return;
        }
        self.mouse("move", event.position, self.held, 0, event.modifiers);
    }

    fn scrolled(&mut self, event: &ScrollEvent) {
        if self.control != BrowserControl::You {
            return;
        }
        let Some((x, y)) = self.at(event.position) else {
            return;
        };
        let delta = event.delta.pixel_delta(px(16.0));
        // The page scrolls the way a trackpad moves, so deltas pass as they are.
        self.send(serde_json::json!({
            "type": "wheel", "x": x, "y": y,
            "dx": -f32::from(delta.x), "dy": -f32::from(delta.y),
            "modifiers": modifier_bits(event.modifiers),
        }));
    }

    fn key(&mut self, kind: &str, key: &gpui::Keystroke, cx: &mut Context<Self>) {
        if self.control != BrowserControl::You {
            return;
        }
        let name = browser_key(&key.key);
        // Paste sends the clipboard as text: the browser cannot see this one.
        if kind == "down" && key.modifiers.secondary(cx) && key.key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.send(serde_json::json!({"type": "text", "text": text}));
            }
            return;
        }
        let mut message = serde_json::json!({
            "type": "key", "kind": kind, "key": name,
            "code": browser_code(&key.key),
            "keyCode": key_code(&key.key),
            "modifiers": modifier_bits(key.modifiers),
        });
        // A modifier that makes a shortcut types nothing.
        if kind == "down" && !key.modifiers.control && !key.modifiers.platform {
            if let Some(text) = key.key_char.as_ref().filter(|text| !text.is_empty()) {
                message["text"] = text.clone().into();
            }
        }
        self.send(message);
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
        let BrowserWatch {
            state: mut updates,
            input,
        } = self.client.sessions.watch_browser(
            &self.session_id,
            tab_id,
            self.picture_width,
            &self.viewer,
        );
        self.input = Some(input);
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
                let keep_going = this.update(cx, |this, cx| {
                    this.control_changed(state.control, state.error.clone(), cx);
                    if this.connect_error != state.connect_error {
                        this.connect_error = state.connect_error.clone();
                        cx.notify();
                    }
                    this.apply(state.status, image, cx)
                });
                if !keep_going.unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(interval).await;
            }
        }));
    }

    fn control_changed(
        &mut self,
        control: BrowserControl,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.pending && (self.control != control || error.is_some()) {
            self.pending = false;
            cx.notify();
        }
        if self.control != control || self.error != error {
            self.control = control;
            self.error = error;
            if control != BrowserControl::You {
                self.held = None;
            }
            cx.notify();
        }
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
            // Out of sight means giving the browser back.
            self.release_quietly();
            self.control = BrowserControl::Agent;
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
        let driving = self.control == BrowserControl::You;
        let view = cx.entity().downgrade();
        self.ensure_running(cx);
        let theme = Theme::current(cx);
        let waiting = match self.status {
            BrowserStreamStatus::Connecting => Some("Connecting to browser…"),
            BrowserStreamStatus::Disconnected => Some("Reconnecting to browser…"),
            BrowserStreamStatus::Streaming => None,
        };
        if let Some(image) = &self.image {
            let size = image.size(0);
            self.picture_size = Some((
                f32::from(size.width.0 as f32),
                f32::from(size.height.0 as f32),
            ));
        }
        div()
            .id("browser-stream")
            .size_full()
            .relative()
            .bg(theme.canvas)
            .track_focus(&self.focus)
            .when(driving, |el| {
                el.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e, w, cx| this.pressed(e, w, cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, e, w, cx| this.pressed(e, w, cx)),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, e, w, cx| this.released(e, w, cx)),
                )
                .on_mouse_up(
                    MouseButton::Right,
                    cx.listener(|this, e, w, cx| this.released(e, w, cx)),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, e, w, cx| this.released(e, w, cx)),
                )
                .on_mouse_move(cx.listener(|this, e, _, _| this.moved(e)))
                .on_scroll(cx.listener(|this, e, _, _| this.scrolled(e)))
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                    this.key("down", &e.keystroke, cx);
                    cx.stop_propagation();
                }))
                .on_key_up(cx.listener(|this, e: &KeyUpEvent, _, cx| {
                    this.key("up", &e.keystroke, cx);
                    cx.stop_propagation();
                }))
            })
            .child(
                canvas(
                    move |bounds, _, cx| {
                        if let Some(view) = view.upgrade() {
                            cx.defer(move |cx| {
                                view.update(cx, |this, _| this.picture = bounds);
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when_some(self.image.clone(), |el, image| {
                el.child(img(image).size_full().object_fit(gpui::ObjectFit::Contain))
            })
            .when_some(waiting.filter(|_| self.image.is_none()), |el, text| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .px(px(16.0))
                        .text_size(px(12.0))
                        .text_color(theme.text_tertiary)
                        .child(text)
                        .when_some(self.connect_error.clone(), |el, why| {
                            el.child(div().text_size(px(11.0)).text_center().child(why))
                        }),
                )
            })
    }
}

impl Focusable for BrowserStreamView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

fn now_nanos() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

fn button_name(button: MouseButton) -> Option<&'static str> {
    match button {
        MouseButton::Left => Some("left"),
        MouseButton::Right => Some("right"),
        MouseButton::Middle => Some("middle"),
        _ => None,
    }
}

/// Alt 1, control 2, meta 4, shift 8, as the browser counts them.
fn modifier_bits(m: Modifiers) -> u8 {
    u8::from(m.alt) | u8::from(m.control) << 1 | u8::from(m.platform) << 2 | u8::from(m.shift) << 3
}

/// The browser's name for a key; printable keys are their character.
fn browser_key(key: &str) -> String {
    match key {
        "enter" => "Enter",
        "escape" => "Escape",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "tab" => "Tab",
        "space" => " ",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        other => other,
    }
    .to_string()
}

fn browser_code(key: &str) -> String {
    match key {
        "space" => "Space".to_string(),
        k if k.len() == 1 && k.chars().all(|c| c.is_ascii_alphabetic()) => {
            format!("Key{}", k.to_uppercase())
        }
        k if k.len() == 1 && k.chars().all(|c| c.is_ascii_digit()) => format!("Digit{k}"),
        k => browser_key(k),
    }
}

/// The Windows virtual key code the browser reports for a key.
fn key_code(key: &str) -> u32 {
    match key {
        "backspace" => 8,
        "tab" => 9,
        "enter" => 13,
        "escape" => 27,
        "space" => 32,
        "pageup" => 33,
        "pagedown" => 34,
        "end" => 35,
        "home" => 36,
        "left" => 37,
        "up" => 38,
        "right" => 39,
        "down" => 40,
        "delete" => 46,
        k if k.len() == 1 => k
            .chars()
            .next()
            .map_or(0, |c| c.to_ascii_uppercase() as u32),
        _ => 0,
    }
}
