//! The agent's browser floating over its chat: a small live card that drags to
//! either side, resizes, tucks into the edge, and opens the full tab.

use std::time::Duration;

use console_core::{AgentBrowserTab, BrowserStreamStatus, ConsoleClient};
use gpui::{
    AnyElement, AppContext, Bounds, Context, DispatchPhase, Entity, EventEmitter, Global,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, StatefulInteractiveElement, Styled, Window, canvas, div,
    point, px,
};

use super::stream::BrowserStreamView;
use super::view::shown_tab;
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

const EDGE_GAP: f32 = 12.0;
/// Room kept for the status pills along the transcript's bottom edge.
const BOTTOM_CLEARANCE: f32 = 52.0;
/// The page area of the server's 1280x800 browser window.
const ASPECT: f32 = 1280.0 / 657.0;
const MIN_WIDTH: f32 = 200.0;
const MAX_WIDTH: f32 = 640.0;
/// A card up to this wide gets the smaller picture.
const SMALL_CARD: f32 = 400.0;
const SMALL_PICTURE: u32 = 640;
const HANDLE_HEIGHT: f32 = 72.0;
/// Movement that turns a press into a drag instead of a click.
const DRAG_SLOP: f32 = 4.0;

/// Where the user last put the card; every chat's card shares it.
struct Placement {
    right: bool,
    /// Position in the free height: 0 at the top, 1 at the bottom.
    height_fraction: f32,
    width: f32,
}

impl Global for Placement {}

impl Default for Placement {
    fn default() -> Self {
        Self {
            right: true,
            height_fraction: 0.0,
            width: 300.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewMode {
    Open,
    Tucked,
    Closed,
}

pub enum AgentBrowserPreviewEvent {
    OpenFull,
}

enum Drag {
    Move {
        grab: Point<Pixels>,
        from: Point<Pixels>,
        /// The card's corner inside the chat area, once it really moves.
        at: Option<Point<Pixels>>,
    },
    Resize {
        from_x: Pixels,
        from_width: f32,
    },
}

pub struct AgentBrowserPreview {
    mode: PreviewMode,
    tab: Option<AgentBrowserTab>,
    working: bool,
    stream: Entity<BrowserStreamView>,
    area: Bounds<Pixels>,
    drag: Option<Drag>,
}

impl EventEmitter<AgentBrowserPreviewEvent> for AgentBrowserPreview {}

impl AgentBrowserPreview {
    pub fn new(client: ConsoleClient, session_id: String, cx: &mut Context<Self>) -> Self {
        // A thumbnail needs no more than this, and each frame redraws the pane.
        let stream =
            cx.new(|cx| BrowserStreamView::new(client, session_id, Duration::from_millis(120), cx));
        cx.observe(&stream, |_, _, cx| cx.notify()).detach();
        Self {
            mode: PreviewMode::Open,
            tab: None,
            working: false,
            stream,
            area: Bounds::default(),
            drag: None,
        }
    }

    pub fn mode(&self) -> PreviewMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: PreviewMode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.drag = None;
        cx.notify();
    }

    pub fn set_context(&mut self, tabs: &[AgentBrowserTab], working: bool, cx: &mut Context<Self>) {
        if self.drag.is_none() {
            let small = cx.default_global::<Placement>().width <= SMALL_CARD;
            self.stream.update(cx, |stream, cx| {
                stream.set_picture_width(small.then_some(SMALL_PICTURE), cx)
            });
        }
        let tab = shown_tab(tabs).cloned();
        if self.tab == tab && self.working == working {
            return;
        }
        let tab_id = tab.as_ref().map(|tab| tab.id.clone());
        self.tab = tab;
        self.working = working;
        self.stream
            .update(cx, |stream, cx| stream.set_tab(tab_id, cx));
        cx.notify();
    }

    fn card_width(&self, placement: &Placement) -> f32 {
        let room = f32::from(self.area.size.width) - 2.0 * EDGE_GAP;
        placement.width.min(room).max(120.0)
    }

    fn free_height(&self, height: f32) -> f32 {
        (f32::from(self.area.size.height) - EDGE_GAP - BOTTOM_CLEARANCE - height).max(0.0)
    }

    fn resting_corner(&self, cx: &mut Context<Self>) -> Point<Pixels> {
        let placement = cx.default_global::<Placement>();
        let (right, fraction) = (placement.right, placement.height_fraction);
        let width = self.card_width(cx.global::<Placement>());
        let x = if right {
            f32::from(self.area.size.width) - width - EDGE_GAP
        } else {
            EDGE_GAP
        };
        point(
            px(x),
            px(EDGE_GAP + fraction * self.free_height(width / ASPECT)),
        )
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let area = self.area;
        match &mut self.drag {
            Some(Drag::Move { grab, from, at }) => {
                let moved = f32::from(position.x - from.x).hypot(f32::from(position.y - from.y));
                if at.is_some() || moved > DRAG_SLOP {
                    let y = (position.y - area.origin.y - grab.y).max(px(EDGE_GAP));
                    *at = Some(point(position.x - area.origin.x - grab.x, y));
                    cx.notify();
                }
            }
            Some(Drag::Resize { from_x, from_width }) => {
                let delta = f32::from(position.x - *from_x);
                let from_width = *from_width;
                let placement = cx.default_global::<Placement>();
                // The handle is on the side away from the edge the card sits on.
                let delta = if placement.right { -delta } else { delta };
                placement.width = (from_width + delta).clamp(MIN_WIDTH, MAX_WIDTH);
                cx.notify();
            }
            None => {}
        }
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        let Some(Drag::Move { at, .. }) = self.drag.take() else {
            cx.notify();
            return;
        };
        let Some(at) = at else {
            cx.emit(AgentBrowserPreviewEvent::OpenFull);
            return;
        };
        let width = self.card_width(cx.default_global::<Placement>());
        let free = self.free_height(width / ASPECT);
        let area_width = f32::from(self.area.size.width);
        let x = f32::from(at.x);
        let off_right = x + width - area_width > width / 4.0;
        let off_left = -x > width / 4.0;
        let placement = cx.default_global::<Placement>();
        placement.height_fraction = if free > 0.0 {
            ((f32::from(at.y) - EDGE_GAP) / free).clamp(0.0, 1.0)
        } else {
            0.0
        };
        placement.right = off_right || (!off_left && x + width / 2.0 > area_width / 2.0);
        if off_right || off_left {
            self.mode = PreviewMode::Tucked;
        }
        cx.notify();
    }

    /// Follows the pointer window-wide while dragging and learns the chat
    /// area's size, which the card's resting place depends on.
    fn tracker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let measure = cx.entity().downgrade();
        let track = cx.entity().downgrade();
        let known = self.area;
        canvas(
            move |bounds, _, cx| {
                if bounds != known {
                    cx.defer(move |cx| {
                        let _ = measure.update(cx, |this, cx| {
                            this.area = bounds;
                            cx.notify();
                        });
                    });
                }
            },
            move |_, _, window, _| {
                // Always listening: a quick click is released before the press
                // has been redrawn.
                let moving = track.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let handled = moving.update(cx, |this, cx| {
                        if this.drag.is_none() {
                            return false;
                        }
                        // A release outside the window never arrives as one.
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.drag_to(event.position, cx);
                        } else {
                            this.drag = None;
                            cx.notify();
                        }
                        true
                    });
                    if handled.unwrap_or(false) {
                        cx.stop_propagation();
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = track.update(cx, |this, cx| {
                            if this.drag.is_some() {
                                this.end_drag(cx);
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn round_button(
        id: &'static str,
        icon: IconName,
        theme: Theme,
        on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .size(px(22.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .bg(theme.surface.opacity(0.85))
            .hover(|style| style.bg(theme.raised))
            // Keep the press from starting a drag on the card below.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx)))
            .child(app_icon(icon, 12.0, theme.text))
            .into_any_element()
    }

    fn render_handle(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let free = self.free_height(HANDLE_HEIGHT);
        let placement = cx.default_global::<Placement>();
        let right = placement.right;
        let top = px(EDGE_GAP + placement.height_fraction * free);
        let handle = div()
            .id("agent-browser-preview-handle")
            .absolute()
            .top(top)
            .w(px(22.0))
            .h(px(HANDLE_HEIGHT))
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border)
            .hover(|style| style.bg(theme.raised.blend(theme.overlay_strong)))
            // The transcript's scrollbar lies under the handle.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| this.set_mode(PreviewMode::Open, cx)));
        if right {
            handle.right_0().rounded_l(px(10.0)).child(app_icon(
                IconName::ChevronLeft,
                14.0,
                theme.text_secondary,
            ))
        } else {
            handle.left_0().rounded_r(px(10.0)).child(app_icon(
                IconName::ChevronRight,
                14.0,
                theme.text_secondary,
            ))
        }
        .into_any_element()
    }

    fn render_card(
        &self,
        tab: &AgentBrowserTab,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rest = self.resting_corner(cx);
        let placement = cx.default_global::<Placement>();
        let right = placement.right;
        let width = self.card_width(cx.global::<Placement>());
        let corner = match &self.drag {
            Some(Drag::Move { at: Some(at), .. }) => *at,
            _ => rest,
        };
        let stream = self.stream.read(cx);
        let state = match stream.status() {
            BrowserStreamStatus::Connecting => Some("Connecting…"),
            BrowserStreamStatus::Disconnected => Some("Reconnecting…"),
            BrowserStreamStatus::Streaming if self.working => Some("Working"),
            BrowserStreamStatus::Streaming => None,
        };
        let why = stream
            .connect_error()
            .filter(|_| stream.status() != BrowserStreamStatus::Streaming)
            .map(str::to_owned);
        let tuck_icon = if right {
            IconName::ChevronRight
        } else {
            IconName::ChevronLeft
        };
        let resize = div()
            .id("agent-browser-preview-resize")
            .absolute()
            .bottom_0()
            .size(px(18.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.drag = Some(Drag::Resize {
                        from_x: event.position.x,
                        from_width: width,
                    });
                    cx.notify();
                }),
            );
        let resize = if right {
            resize.left_0().cursor_nesw_resize()
        } else {
            resize.right_0().cursor_nwse_resize()
        };
        let label = div()
            .absolute()
            .bottom(px(8.0))
            .max_w(px(width - 40.0))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(8.0))
            .bg(theme.surface.opacity(0.85))
            .child(
                div()
                    .truncate()
                    .text_size(px(11.0))
                    .text_color(theme.text)
                    .child(site_label(tab)),
            )
            .children(state.map(|state| {
                div()
                    .text_size(px(10.0))
                    .text_color(theme.text_secondary)
                    .child(state)
            }))
            .children(why.map(|why| {
                div()
                    .truncate()
                    .text_size(px(10.0))
                    .text_color(theme.text_tertiary)
                    .child(why)
            }));
        // Opposite the resize corner.
        let label = if right {
            label.right(px(8.0))
        } else {
            label.left(px(8.0))
        };
        div()
            .id("agent-browser-preview")
            .absolute()
            .left(corner.x)
            .top(corner.y)
            .w(px(width))
            .h(px(width / ASPECT))
            .occlude()
            .cursor_pointer()
            .rounded(px(12.0))
            .overflow_hidden()
            .bg(theme.canvas)
            .border_1()
            .border_color(theme.border_strong)
            .shadow_lg()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.drag = Some(Drag::Move {
                        grab: event.position - this.area.origin - corner,
                        from: event.position,
                        at: None,
                    });
                    cx.notify();
                }),
            )
            .child(self.stream.clone())
            .child(label)
            .child(
                div()
                    .absolute()
                    .top(px(8.0))
                    .left(px(8.0))
                    .flex()
                    .gap(px(6.0))
                    .child(Self::round_button(
                        "agent-browser-preview-close",
                        IconName::X,
                        theme,
                        |this, cx| this.set_mode(PreviewMode::Closed, cx),
                        cx,
                    ))
                    .child(Self::round_button(
                        "agent-browser-preview-tuck",
                        tuck_icon,
                        theme,
                        |this, cx| this.set_mode(PreviewMode::Tucked, cx),
                        cx,
                    )),
            )
            .child(resize)
            .into_any_element()
    }
}

fn site_label(tab: &AgentBrowserTab) -> String {
    let host = tab
        .url
        .split_once("://")
        .and_then(|(_, rest)| rest.split(['/', '?', '#']).next())
        .map(|host| host.trim_start_matches("www."))
        .unwrap_or_default();
    if !host.is_empty() {
        host.to_string()
    } else if !tab.title.trim().is_empty() {
        tab.title.clone()
    } else {
        "New tab".to_string()
    }
}

impl Render for AgentBrowserPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let measured = self.area.size.width > px(0.0);
        let body = match (self.mode, self.tab.clone()) {
            (PreviewMode::Open, Some(tab)) if measured => Some(self.render_card(&tab, theme, cx)),
            (PreviewMode::Tucked, Some(_)) if measured => Some(self.render_handle(theme, cx)),
            _ => None,
        };
        div()
            .absolute()
            .inset_0()
            .child(self.tracker(cx))
            .children(body)
    }
}
