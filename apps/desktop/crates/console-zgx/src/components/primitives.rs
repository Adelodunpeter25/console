//! UI primitives ported from GPUI `console-ui/src/primitives/`.
//!
//! The grammar changes, the component names, metrics and layout stay the
//! same. Where a GPUI capability has no zgx counterpart, the port follows
//! zgx's own idiom and the gap is called out on the item:
//!
//! - `menu`: GPUI's deferred anchored cards, focus contexts and key bindings
//!   are zgx's built-in `menu`/`popover` portals and `View::context_menu`.
//! - `scrollbar`: GPUI's painted overlay canvas is zgx's built-in scrollbar,
//!   tuned through `ScrollbarStyle`.
//! - `motion`: GPUI's entity-pulse clock becomes a shared tick loop over
//!   reactive signals; rotations ride `reactive_style`.
//! - `icons`: colours ride the parent's text colour (zgx SVGs tint through
//!   `currentColor`), so the explicit `color` argument of GPUI's `icon` is
//!   gone. File-type marks render through the tinted path, because zgx
//!   `icons.rs` keeps untinted `SvgData` private.

#![allow(dead_code)]

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use console_core::ToolCall;
use zgx::{
    compose::{
        Context, ContextMenuEvent, Placement, PlacementEdge as Edge, PlacementSide as Side,
        ScrollbarStyle, Tooltip, View, prelude::*,
    },
    reactive::Signal,
    scene::Color,
    theme::{ColorToken, tok, token},
};

use crate::icons::{FileTypeIcon, IconName, app_icon};

/// A colour token from its interned id (`tok::…` or `token("…")`), for places
/// that hand colours around as values.
fn ct(id: zgx::theme::TokenId) -> ColorToken {
    ColorToken(id)
}

// ---------------------------------------------------------------------------
// animations.rs — animation curves and interpolation
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// motion.rs — shared pulse clock for repeating loaders
// ---------------------------------------------------------------------------

/// Repeat-tick interval (~30 fps): visually equivalent for these chunky
/// pulses and spins at a quarter of a ProMotion display's redraws.
const PULSE_TICK: Duration = Duration::from_millis(33);

/// How long a lease stays on the tick list after it last renewed. One lease
/// outlives a few missed frames; an unmounted loader's component drops its
/// task and its lease, letting the clock park.
const PULSE_LEASE: Duration = Duration::from_millis(300);

/// The rotating `loader-circle` spinners' period.
const SPINNER_PERIOD: Duration = Duration::from_millis(900);

struct Lease {
    until: Instant,
    period: Duration,
    stride: u32,
    ticks: u64,
    phase: Signal<f32>,
}

#[derive(Default)]
struct PulseClock {
    leases: Vec<Lease>,
    running: bool,
}

thread_local! {
    static CLOCK: RefCell<PulseClock> = RefCell::new(PulseClock::default());
    static PULSE_EPOCH: Instant = Instant::now();
}

/// A signal riding the shared pulse clock: it advances through 0..1 once per
/// `period`, ticking every `stride`-th 30 fps tick, for as long as the
/// component that asked for it stays mounted.
///
/// This replaces GPUI's `Pulse` element and its `Entity`-per-loader trick:
/// zgx redraws exactly what reads the signal, so no per-loader isolation is
/// needed.
pub fn pulse_signal(cx: &mut Context, period: Duration, stride: u32) -> Signal<f32> {
    let phase = cx.state(0.0_f32);
    CLOCK.with_borrow_mut(|clock| {
        clock.leases.push(Lease {
            until: Instant::now() + PULSE_LEASE,
            period,
            stride: stride.max(1),
            ticks: 0,
            phase: phase.clone(),
        });
    });
    start_pulse_clock(cx);
    phase
}

fn start_pulse_clock(cx: &mut Context) {
    let already = CLOCK.with_borrow(|clock| clock.running);
    if already {
        return;
    }
    CLOCK.with_borrow_mut(|clock| clock.running = true);
    cx.tasks().spawn(async move {
        loop {
            zgx::timer::sleep(PULSE_TICK).await;
            let parked = CLOCK.with_borrow_mut(|clock| {
                let now = Instant::now();
                clock.leases.retain(|lease| lease.until > now);
                if clock.leases.is_empty() {
                    clock.running = false;
                    return true;
                }
                for lease in &mut clock.leases {
                    lease.ticks += 1;
                    if lease.ticks % lease.stride.max(1) as u64 != 0 {
                        continue;
                    }
                    let elapsed = now.duration_since(PULSE_EPOCH.with(|epoch| *epoch));
                    let phase = (elapsed.as_secs_f32() / lease.period.as_secs_f32()).fract();
                    lease.phase.set(phase);
                }
                false
            });
            if parked {
                break;
            }
        }
    });
}

/// A rotating loader icon riding the shared clock.
pub fn spin(icon: IconName, size: f32) -> View {
    spinner(icon, size, 1)
}

/// A rotating loader at every second tick (~15 fps).
pub fn spin_slow(icon: IconName, size: f32) -> View {
    spinner(icon, size, 2)
}

fn spinner(icon: IconName, size: f32, stride: u32) -> View {
    component(move |cx| {
        let phase = pulse_signal(cx, SPINNER_PERIOD, stride);
        let rotation = phase.clone();
        div()
            .child(app_icon(icon, size))
            .reactive_style(move || Styles::new().rotate(rotation.get() * std::f32::consts::TAU))
    })
}

// ---------------------------------------------------------------------------
// ring.rs — donut glyph: a faint track ring with coloured arcs from 12 o'clock
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// transparency.rs — checkerboard backdrop for image previews
// ---------------------------------------------------------------------------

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
    surface.fill(Path::rectangle(zgx::scene::Rect::new(0., 0., width, height)), Color(0xCC, 0xCC, 0xCC, 255));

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
            surface.fill(Path::rectangle(zgx::scene::Rect::new(x, y, cell_w, cell_h)), light);
        }
    }
    surface
}

// ---------------------------------------------------------------------------
// scrollbar.rs — overlay scrollbar, via zgx's built-in scrollbar
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// tooltip.rs — Waku's tooltip surface
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// text_field.rs — a styled text field shell
// ---------------------------------------------------------------------------

/// A simple styled text field wrapper — a fixed-height bordered input shell
/// with an optional leading icon and accent border while focused. Like the
/// GPUI original it draws state only; wire the editing itself through zgx's
/// `text_input` where a live field is wanted.
#[derive(Default)]
pub struct TextField {
    id: Option<String>,
    icon: Option<IconName>,
    placeholder: Option<String>,
    value: String,
    focused: bool,
}

impl TextField {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: Some(id.into()),
            ..Self::default()
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn view(self) -> View {
        let border_color = if self.focused {
            ColorToken(token("console.accent"))
        } else {
            tok::BORDER_STRONG
        };
        let value = self.value;
        let empty = value.is_empty();
        let mut field = row()
            .h(30.)
            .px(8.)
            .gap(6.)
            .rounded(7.)
            .border_1()
            .border_color(border_color)
            .bg(token("console.surface"))
            .items_center()
            .text_color(token("console.text_ghost"));
        if let Some(id) = self.id {
            field = field.id(id);
        }
        if let Some(icon) = self.icon {
            field = field.child(app_icon(icon, 12.5));
        }
        field.child(
            div()
                .grow()
                .min_w(0.)
                .text_size(12.5)
                .text_color(if empty {
                    token("console.text_ghost")
                } else {
                    token("console.text")
                })
                .truncate()
                .child(if empty {
                    self.placeholder.unwrap_or_default()
                } else {
                    value
                }),
        )
    }
}

impl From<TextField> for View {
    fn from(field: TextField) -> Self {
        field.view()
    }
}

// ---------------------------------------------------------------------------
// menu.rs — context menus and dropdown menus
// ---------------------------------------------------------------------------

/// Vertical gap between a trigger and its anchored card.
const TRIGGER_GAP: f32 = 4.0;

/// One row of a menu. Built into zgx menu rows at open time; where GPUI's
/// callbacks received `(&mut Window, &mut App)`, zgx actions take no context,
/// so handlers are plain `Fn()`.
pub enum MenuItem {
    Entry {
        label: String,
        icon: Option<IconName>,
        /// Draws a trailing check, for menus that present a current choice.
        selected: bool,
        /// Shown greyed and inert. Preferred over omitting the row when the
        /// action is temporarily unavailable, so the menu keeps a stable shape.
        disabled: bool,
        /// Optional keyboard shortcut displayed at the trailing edge.
        shortcut: Option<String>,
        /// Use the destructive theme color while keeping the item interactive.
        destructive: bool,
        on_click: Rc<dyn Fn()>,
    },
    /// A caller-drawn row, for choices that need more than a label — a badge,
    /// a secondary line, an inline swatch. Clickable when `on_click` is set.
    Custom {
        view: View,
        on_click: Option<Rc<dyn Fn()>>,
    },
    /// A non-interactive caption grouping the rows beneath it.
    Header(String),
    Separator,
}

impl MenuItem {
    pub fn new(label: impl Into<String>, on_click: impl Fn() + 'static) -> Self {
        Self::Entry {
            label: label.into(),
            icon: None,
            selected: false,
            disabled: false,
            shortcut: None,
            destructive: false,
            on_click: Rc::new(on_click),
        }
    }

    /// A caller-drawn row.
    pub fn custom(view: View) -> Self {
        Self::Custom {
            view,
            on_click: None,
        }
    }

    pub fn on_click(mut self, handler: impl Fn() + 'static) -> Self {
        if let Self::Custom { on_click, .. } = &mut self {
            *on_click = Some(Rc::new(handler));
        }
        self
    }

    pub fn selected(mut self, value: bool) -> Self {
        if let Self::Entry { selected, .. } = &mut self {
            *selected = value;
        }
        self
    }

    pub fn disabled(mut self, value: bool) -> Self {
        if let Self::Entry { disabled, .. } = &mut self {
            *disabled = value;
        }
        self
    }

    /// Display a keyboard shortcut beside this menu item.
    pub fn shortcut(mut self, value: impl Into<String>) -> Self {
        if let Self::Entry { shortcut, .. } = &mut self {
            *shortcut = Some(value.into());
        }
        self
    }

    /// Mark this menu item as destructive.
    pub fn destructive(mut self, value: bool) -> Self {
        if let Self::Entry { destructive, .. } = &mut self {
            *destructive = value;
        }
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        if let Self::Entry { icon: slot, .. } = &mut self {
            *slot = Some(icon);
        }
        self
    }
}

/// Cross-frame state for one context menu: zgx's menu and popover portals are
/// driven by an open signal, so the handle carries that instead of GPUI's
/// focus handles, scroll handle and recorded trigger bounds. Build one with
/// [`MenuHandle::new`] inside the component that owns the menu site.
#[derive(Clone)]
pub struct ContextMenuHandle {
    open: Signal<bool>,
}

impl ContextMenuHandle {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            open: cx.state(false),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn close(&self) {
        self.open.set(false);
    }

    /// Toggle the surface, as a trigger's click would.
    pub fn toggle(&self) {
        self.open.set(!self.open.get());
    }

    /// The open signal the portals read, for callers that want to drive the
    /// menu from their own state.
    pub fn open_signal(&self) -> Signal<bool> {
        self.open.clone()
    }
}

/// Where a dropdown's card sits relative to its trigger.
///
/// Side matters as much as alignment here: the composer's controls live at the
/// bottom of the window, so their menus have to grow upward or they open off
/// screen and get snapped back over the trigger.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MenuAlign {
    /// Below the trigger, left edges aligned.
    #[default]
    BelowLeft,
    /// Below the trigger, right edges aligned.
    BelowRight,
    /// Above the trigger, left edges aligned.
    AboveLeft,
    /// Above the trigger, right edges aligned.
    AboveRight,
}

impl MenuAlign {
    fn above(self) -> bool {
        matches!(self, Self::AboveLeft | Self::AboveRight)
    }

    fn right_aligned(self) -> bool {
        matches!(self, Self::BelowRight | Self::AboveRight)
    }

    /// zgx's placement model (a side plus an edge alignment) covers every
    /// GPUI alignment; its portal does the flip and shift work that GPUI's
    /// `resolve_floating_placement` did by hand.
    pub fn placement(self) -> Placement {
        Placement {
            side: if self.above() { Side::Top } else { Side::Bottom },
            align: if self.right_aligned() { Edge::End } else { Edge::Start },
            offset: TRIGGER_GAP,
        }
    }
}

/// Build a menu item list into zgx menu rows. Headers and separators are
/// styled views, which zgx's menu accepts beside its `menu_item`s.
fn items_into_views(items: Vec<MenuItem>) -> Vec<View> {
    items
        .into_iter()
        .map(|item| match item {
            MenuItem::Separator => div()
                .my(4.)
                .mx(6.)
                .h(1.)
                .shrink_0()
                .bg(token("console.border")),
            MenuItem::Header(label) => div()
                .px(10.)
                .pt(6.)
                .pb(2.)
                .text_size(10.)
                .line_height(14.)
                .font_weight(500)
                .text_color(token("console.text_tertiary"))
                .child(label),
            MenuItem::Entry {
                label,
                icon,
                selected,
                disabled,
                shortcut,
                destructive,
                on_click,
            } => {
                let mut row = menu_item(label);
                if selected {
                    row = row.menu_checked(true).font_weight(500);
                }
                if disabled {
                    row = row.disabled(true);
                }
                if destructive {
                    row = row.text_color(token("console.badge"));
                }
                if let Some(shortcut) = shortcut {
                    row = row.shortcut(shortcut);
                }
                if let Some(icon) = icon {
                    row = row.child(app_icon(icon, 12.));
                }
                if !disabled {
                    let on_click = on_click.clone();
                    row = row.on_click(move || on_click());
                }
                row
            }
            MenuItem::Custom { view, on_click } => match on_click {
                Some(on_click) => div().child(view).on_click(move || on_click()),
                None => div().child(view),
            },
        })
        .collect()
}

/// A dropdown menu anchored under its trigger, toggled by a left click.
///
/// Unlike a context menu it aligns to the trigger rather than the pointer;
/// zgx's portal keeps the anchor's bounds itself.
pub fn dropdown_menu(
    trigger: View,
    label: impl Into<String>,
    handle: &ContextMenuHandle,
    align: MenuAlign,
    items: Vec<MenuItem>,
) -> View {
    zgx::compose::menu(label, handle.open.clone(), trigger)
        .placement(align.placement())
        .min_w(176.)
        .max_w(320.)
        .rounded(9.)
        .border_1()
        .border_color(tok::BORDER_STRONG)
        .bg(token("console.raised"))
        .shadow(tok::SHADOW_LG)
        .py(4.)
        .children(items_into_views(items))
}

/// The same dropdown with a minimum card width, for lists of long labels.
pub fn dropdown_menu_with_min_width(
    trigger: View,
    label: impl Into<String>,
    handle: &ContextMenuHandle,
    align: MenuAlign,
    min_width: f32,
    items: Vec<MenuItem>,
) -> View {
    dropdown_menu(trigger, label, handle, align, items).min_w(min_width)
}

/// A dropdown-anchored panel holding arbitrary content.
///
/// Same trigger, anchoring and dismissal as [`dropdown_menu`], but the card
/// draws no chrome — the content owns its own surface — and zgx's popover
/// takes no focus, so a search field inside can.
pub fn popover(
    trigger: View,
    label: impl Into<String>,
    handle: &ContextMenuHandle,
    align: MenuAlign,
    content: View,
) -> View {
    zgx::compose::popover(label, handle.open.clone(), trigger)
        .placement(align.placement())
        .child(content)
}

/// Toggle a [`dropdown_menu`] as if its trigger were clicked, for keyboard
/// shortcuts.
pub fn toggle_dropdown(handle: &ContextMenuHandle) {
    handle.toggle();
}

/// Toggle a [`popover`] as if its trigger were clicked, for keyboard shortcuts.
pub fn toggle_popover(handle: &ContextMenuHandle) {
    handle.toggle();
}

/// Attach a context menu to `element`.
///
/// `items` is called only when the menu opens, so building the item list —
/// which may capture message content or run availability checks — never costs
/// anything on an ordinary frame, as in the GPUI original.
pub fn context_menu(
    element: View,
    items: impl Fn() -> Vec<MenuItem> + 'static,
) -> View {
    let items = items;
    element.context_menu(move |_| items_into_views(items()))
}

/// [`context_menu`] that only opens when `hit` accepts the event, for
/// elements where just part of the surface (one link in a paragraph) has a
/// menu. The event carries the window point and the position inside the view.
pub fn context_menu_where(
    element: View,
    hit: impl Fn(&ContextMenuEvent) -> bool + 'static,
    items: impl Fn() -> Vec<MenuItem> + 'static,
) -> View {
    let hit = hit;
    let items = items;
    element.context_menu(move |event| {
        if !hit(event) {
            return Vec::new();
        }
        items_into_views(items())
    })
}

// ---------------------------------------------------------------------------
// file_icons.rs — filename and path → file-type icon resolution
// ---------------------------------------------------------------------------

/// The icon key for a file name or path, following
/// `console_shared::icons::file_icon_key`'s rules: file-name rules first
/// (lockfiles, configs, dotfiles), then the extension, then `file`. The
/// shared crate is not a dependency of `console-zgx`, so the tables live
/// here until it is; keep both copies in step.
fn file_icon_key(path_or_name: &str) -> &'static str {
    let name = path_or_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path_or_name)
        .to_ascii_lowercase();
    if let Some(key) = named_icon(&name) {
        return key;
    }
    let extension = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[dot + 1..],
        _ => "",
    };
    extension_icon(extension).unwrap_or("file")
}

fn named_icon(name: &str) -> Option<&'static str> {
    if name.starts_with("readme") {
        Some("readme")
    } else if name.starts_with("license")
        || name.starts_with("licence")
        || name.starts_with("copying")
    {
        Some("certificate")
    } else if name.starts_with("dockerfile") || name.starts_with("compose.") {
        Some("docker")
    } else if name == "cmakelists.txt" || name.starts_with("cmake.") {
        Some("cmake")
    } else if name == "makefile" || name.starts_with("makefile.") || name == "justfile" {
        Some("makefile")
    } else if matches!(name, "cargo.toml" | "cargo.lock" | "rust-toolchain.toml") {
        Some("rust")
    } else if matches!(name, "go.mod" | "go.sum" | "go.work") {
        Some("go")
    } else if name == "pyproject.toml" || name == "pipfile" || name.starts_with("requirements") {
        Some("python")
    } else if matches!(name, "bun.lock" | "bun.lockb" | "bunfig.toml") {
        Some("bun")
    } else if name.starts_with("pnpm-") || name == ".pnpmfile.cjs" {
        Some("pnpm")
    } else if name == "yarn.lock" || name.starts_with(".yarnrc") {
        Some("yarn")
    } else if name == "package.json" {
        Some("nodejs")
    } else if name == "package-lock.json" {
        Some("npm")
    } else if name.starts_with("tsconfig.") {
        Some("typescript")
    } else if name.starts_with("jsconfig.") {
        Some("javascript")
    } else if matches!(
        name,
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitconfig"
    ) {
        Some("git")
    } else if name == ".editorconfig" {
        Some("editorconfig")
    } else if name.starts_with(".env") {
        Some("settings")
    } else if name.starts_with(".prettier") || name.starts_with("prettier.config.") {
        Some("prettier")
    } else if name.starts_with(".eslint") || name.starts_with("eslint.config.") {
        Some("eslint")
    } else if name == "biome.json" {
        Some("biome")
    } else if name == "pom.xml" {
        Some("java")
    } else {
        None
    }
}

fn extension_icon(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "rust",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "jsx" | "tsx" => "react",
        "py" | "pyi" | "pyw" => "python",
        "go" => "go",
        "c" | "h" | "m" => "c",
        "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "mm" => "cpp",
        "cs" => "csharp",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "java" | "class" => "java",
        "rb" => "ruby",
        "php" => "php",
        "html" | "htm" => "html",
        "css" | "less" => "css",
        "scss" | "sass" => "sass",
        "json" | "jsonc" | "jsonl" => "json",
        "yaml" | "yml" => "yaml",
        "toml" | "ini" | "cfg" | "conf" | "config" | "env" => "settings",
        "xml" | "xsl" | "plist" => "xml",
        "md" | "mdx" | "markdown" => "markdown",
        "sh" | "bash" | "zsh" | "fish" => "console",
        "ps1" | "psm1" => "powershell",
        "sql" | "db" | "sqlite" | "sqlite3" => "database",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "ico" | "tiff" => "image",
        "svg" => "svg",
        "pdf" => "pdf",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "audio",
        "mp4" | "mov" | "avi" | "webm" | "mkv" => "video",
        "zip" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "tar" | "jar" => "zip",
        "wasm" | "wat" => "webassembly",
        "svelte" => "svelte",
        "vue" => "vue",
        "tf" | "tfvars" => "terraform",
        "graphql" | "gql" => "graphql",
        "lua" => "lua",
        "dart" => "dart",
        "astro" => "astro",
        "coffee" | "cson" => "coffee",
        "cr" => "crystal",
        "ex" | "exs" => "elixir",
        "elm" => "elm",
        "erl" | "hrl" => "erlang",
        "clj" | "cljs" | "cljc" | "edn" => "clojure",
        "hs" | "lhs" => "haskell",
        "hx" | "hxml" => "haxe",
        "jinja" | "jinja2" | "j2" => "jinja",
        "jl" => "julia",
        "ml" | "mli" => "ocaml",
        "pl" | "pm" => "perl",
        "prisma" => "prisma",
        "pug" | "jade" => "pug",
        "scala" | "sbt" | "sc" => "scala",
        "sol" => "solidity",
        "tex" | "sty" | "cls" => "tex",
        "xaml" => "xaml",
        "zig" => "zig",
        "nix" => "nix",
        "proto" => "proto",
        "diff" | "patch" => "diff",
        "exe" | "dll" | "so" | "dylib" => "exe",
        "lock" => "lock",
        _ => return None,
    })
}

/// Highlight language for an extension.
fn extension_lang(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "rust",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "mts" | "cts" | "tsx" => "typescript",
        "py" | "pyi" | "pyw" => "python",
        "go" => "go",
        "c" | "h" | "m" => "c",
        "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "mm" => "cpp",
        "cs" => "csharp",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "java" | "class" => "java",
        "rb" => "ruby",
        "php" => "php",
        "html" | "htm" => "html",
        "css" | "less" => "css",
        "scss" | "sass" => "scss",
        "json" | "jsonc" | "jsonl" => "json",
        "yaml" | "yml" => "yaml",
        "toml" | "ini" | "cfg" | "conf" | "config" => "toml",
        "xml" | "xsl" | "plist" => "xml",
        "md" | "mdx" | "markdown" => "markdown",
        "sh" | "bash" | "zsh" | "fish" => "bash",
        "sql" => "sql",
        "svelte" | "vue" => "html",
        "graphql" | "gql" => "graphql",
        "diff" | "patch" => "diff",
        _ => return None,
    })
}

/// Language tag for a file path, for syntax highlighting.
pub fn lang_tag_for_path(path: &str) -> Option<&'static str> {
    let basename = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match basename.to_ascii_lowercase().as_str() {
        "dockerfile" => return Some("dockerfile"),
        "makefile" => return Some("makefile"),
        _ => {}
    }
    let ext = match basename.rfind('.') {
        Some(dot) if dot > 0 => basename[dot + 1..].to_ascii_lowercase(),
        _ => String::new(),
    };
    extension_lang(&ext)
}

/// Resolve a full path to its icon key, using the basename.
pub fn file_icon_for_path(path: &str) -> &'static str {
    file_icon_key(path)
}

/// Resolve a filename to its file-type icon key.
pub fn file_icon_for_name(name: &str) -> &'static str {
    file_icon_key(name)
}

/// The typed icon for a file name or path, for callers that style the icon
/// themselves.
pub fn file_type_icon_name(path_or_name: &str) -> IconName {
    IconName::FileType(
        FileTypeIcon::from_key(file_icon_key(path_or_name)).unwrap_or(FileTypeIcon::File),
    )
}

/// Render the file-type icon for a filename or path.
///
/// Gap: the GPUI original drew these multicolor brand marks untinted so their
/// authored colours survive; zgx `icons.rs` keeps untinted `SvgData` private,
/// so this goes through the tinted path and follows the parent's text colour.
pub fn file_type_icon(path_or_name: &str, size: f32) -> View {
    app_icon(file_type_icon_name(path_or_name), size)
}

/// Resolve a fenced-code language tag (e.g. "ts", "python") to its typed
/// file-type icon. Returns `None` for unknown/empty tags so the caller can
/// fall back to a text-only header.
pub fn file_icon_for_language(tag: &str) -> Option<IconName> {
    let tag = tag.trim().to_ascii_lowercase();
    if tag.is_empty() {
        return None;
    }
    let key = match tag.as_str() {
        "bash" | "sh" | "zsh" | "fish" | "shell" | "shellscript" | "console" => "console",
        "python" | "python3" => "python",
        "typescript" => "typescript",
        "javascript" | "node" => "javascript",
        "golang" => "go",
        "c++" | "cc" => "cpp",
        "c#" => "csharp",
        "rust" => "rust",
        "dockerfile" | "docker" => "docker",
        "makefile" | "make" => "makefile",
        "kotlin" => "kotlin",
        "swift" => "swift",
        "java" => "java",
        "ruby" => "ruby",
        "php" => "php",
        "html" => "html",
        "css" => "css",
        "json" => "json",
        "yaml" => "yaml",
        "toml" => "settings",
        "xml" => "xml",
        "markdown" => "markdown",
        "sql" => "database",
        "graphql" => "graphql",
        "diff" => "diff",
        "tsx" => "react",
        "jsx" => "react",
        other => other,
    };
    FileTypeIcon::from_key(key).map(IconName::FileType)
}

/// Basename of a path, handling both separator styles.
pub fn base_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

// ---------------------------------------------------------------------------
// mod.rs — shared icon helpers and small composed primitives
// ---------------------------------------------------------------------------

/// A monochrome icon from the embedded set, tinted via the parent's text
/// colour (zgx SVGs read `currentColor`, so the GPUI `color` argument is gone:
/// set `.text_color(..)` on the wrapper instead).
pub fn icon(name: IconName, size: f32) -> View {
    app_icon(name, size)
}

/// Brand hue for each provider. Gap: GPUI picked the neutral branch from
/// `theme.is_dark`; zgx keeps that off this module, so the neutral is fixed
/// mid-grey and a caller that cares can colour it itself.
pub fn provider_color(provider: &str) -> Color {
    match provider {
        "antigravity" => Color(0xE2, 0x79, 0x5B, 255),
        "claude" | "anthropic" => Color(0xD9, 0x77, 0x57, 255),
        "deepseek" => Color(0x4D, 0x6B, 0xFE, 255),
        _ => Color(0x8A, 0x8A, 0x8A, 255),
    }
}

/// Recognizable provider marks, falling back to the generic bot.
pub fn provider_icon(provider: &str) -> IconName {
    IconName::provider(provider)
}

/// Map a status to its colour token.
pub fn status_color(status: &str) -> ColorToken {
    match status {
        "idle" => ct(token("console.text_ghost")),
        "working" => ct(token("console.accent")),
        "needs_attention" => ct(token("console.badge")),
        "done" => ct(token("console.success")),
        _ => ct(token("console.text_ghost")),
    }
}

/// Map a tool call to its glyph via the server-classified icon key
/// (tools.ToolIconKey, classify.go). Old sessions predating
/// classification (no icon key) fall back to the generic wrench.
pub fn activity_icon_for_call(call: &ToolCall) -> IconName {
    icon_from_key(call.icon.as_deref().unwrap_or(""))
}

fn icon_from_key(key: &str) -> IconName {
    match key {
        "sparkle" => IconName::Sparkle,
        "terminal" => IconName::Terminal,
        "code" => IconName::FileType(FileTypeIcon::Javascript),
        "pencil" => IconName::Pencil,
        "file" => IconName::File,
        "folder" => IconName::Folder,
        "search" => IconName::Search,
        "globe" => IconName::Globe,
        "computer" => IconName::Computer,
        "chart" => IconName::ChartColumn,
        "list" => IconName::List,
        "memory" => IconName::MemoryStick,
        "package" => IconName::Package,
        _ => IconName::Wrench,
    }
}

/// A compact chip used as a dropdown-menu trigger.
#[derive(Clone)]
pub struct MenuChip {
    icon: Option<IconName>,
    label: String,
    caret: bool,
    outlined: bool,
    selected: bool,
    disabled: bool,
    height: Option<f32>,
    background: Option<ColorToken>,
}

impl MenuChip {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            icon: None,
            label: label.into(),
            caret: true,
            outlined: false,
            selected: false,
            disabled: false,
            height: None,
            background: None,
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn background(mut self, background: ColorToken) -> Self {
        self.background = Some(background);
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn outlined(mut self) -> Self {
        self.outlined = true;
        self
    }

    pub fn caret(mut self, caret: bool) -> Self {
        self.caret = caret;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn view(self) -> View {
        let mut chip = div()
            .h(self.height.unwrap_or(if self.outlined { 30.0 } else { 24.0 }))
            .px(if self.outlined { 10.0 } else { 7.0 })
            .rounded(if self.outlined { 7.0 } else { 6.0 })
            .gap(6.)
            .items_center()
            .text_size(11.5)
            .line_height(14.)
            .cursor(Cursor::Default)
            .focus(|style| style.border_1().border_color(token("console.accent")));
        if self.outlined {
            chip = chip
                .border_1()
                .border_color(tok::BORDER_STRONG)
                .bg(self.background.unwrap_or_else(|| ct(token("console.raised"))));
        }
        if self.selected {
            chip = chip.bg(token("console.overlay"));
        }
        if !self.disabled {
            chip = chip.hover(|style| style.bg(token("console.overlay")));
        }
        if self.disabled {
            chip = chip.opacity(0.7);
        }
        if let Some(icon) = self.icon {
            chip = chip.child(app_icon(icon, 10.5));
        }
        chip = chip.child(
            div()
                .min_w(0.)
                .truncate()
                .text_color(token("console.text_secondary"))
                .child(self.label),
        );
        if self.caret {
            chip = chip.child(app_icon(IconName::ChevronDown, 9.));
        }
        chip
    }
}

/// Inline link-like dropdown trigger for project name selectors.
#[derive(Clone)]
pub struct ProjectNameSelector {
    label: String,
    selected: bool,
}

impl ProjectNameSelector {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            selected: false,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn view(self) -> View {
        let underline_color = if self.selected {
            token("console.text_secondary")
        } else {
            token("console.text_tertiary")
        };
        // The underline: GPUI drew a dashed line from a canvas pinned over
        // the label; a canvas brush takes no token in zgx, so the port draws
        // a solid hairline that still follows the theme.
        div()
            .relative()
            .shrink_0()
            .cursor(Cursor::Default)
            .focus(|style| style.border_1().border_color(token("console.accent")))
            .child(self.label)
            .child(
                // GPUI drew a dashed underline from a canvas; a canvas brush
                // takes no token in zgx, so the port draws a solid hairline
                // that still follows the theme.
                div()
                    .absolute()
                    .left(0.)
                    .bottom(0.)
                    .w_full()
                    .h(1.)
                    .bg(underline_color),
            )
    }
}
