//! Context menus and dropdown menus.
//!
//! Both share one card and one dismissal model; they differ only in where they
//! anchor — a context menu at the pointer, a dropdown under its trigger.
//!
//! A menu is built lazily: the item list is only constructed once the menu
//! actually opens, and while closed the wrapper contributes one `Rc<Cell>` read
//! and no children. The open menu renders through `deferred(anchored(..))` so it
//! escapes its row's clipping and paints above every sibling.
//!
//! Dismissal follows Zed's own context menus:
//!
//! - **Click outside** uses `on_mouse_down_out`, which tests the card's own
//!   hitbox during the capture phase. An occluding full-window backdrop would
//!   also work but has to guess the window size and swallows hover elsewhere.
//!   A left click on the trigger is exempt — capture runs before the trigger's
//!   bubble-phase toggle, so closing here would make the toggle see a closed
//!   menu and reopen it.
//! - **Escape** is an action bound in the menu's own key context, so it beats
//!   the transcript's `escape` binding instead of also cancelling the turn.
//! - **Focus** is taken two frames after opening. Deferred elements are not
//!   linked into the dispatch tree until after the deferred draw runs, so
//!   focusing any earlier silently does nothing — and then no key reaches the
//!   menu at all.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, Display, Element, ElementId, FocusHandle, FontWeight, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, LayoutId, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Position, RenderOnce, ScrollHandle, SharedString,
    Size, StatefulInteractiveElement, Style, Styled, Window, actions, anchored, canvas, deferred,
    div, prelude::FluentBuilder, px,
};

actions!(
    console_menu,
    [
        DismissMenu,
        SelectNextEntry,
        SelectPreviousEntry,
        SelectNextTab,
        SelectPreviousTab,
        ConfirmEntry
    ]
);

/// Key context the open menu declares, and the scope its bindings live in.
///
/// Public so window-level shortcuts (e.g. the model picker's `/`-to-focus
/// binding) can scope themselves to open menus without duplicating the
/// literal.
pub const MENU_CONTEXT: &str = "ConsoleMenu";

/// Vertical gap between a trigger and its anchored card.
const TRIGGER_GAP: f32 = 4.0;

/// A text field inside an open panel, such as a picker's filter box.
///
/// The field holds real focus the whole time — the list's selection is drawn,
/// never focused, which is how Zed's picker works. So the list's keys have to
/// be claimed from under the focused field, and only a binding can do that:
/// `enter`, `tab`, and the arrows reach the field as *actions*, and an action
/// consumes the keystroke before any `on_key_down` listener above it ever runs.
const PANEL_FIELD_CONTEXT: &str = "ConsoleMenu > ComposerInput";

/// Bind the menu's own keys. Called once at startup.
///
/// Must run after [`crate::input::init`]: these share a context depth with the
/// field's own bindings, and the tie goes to whichever was registered last.
/// That is what lets `enter` here beat the field's submit.
pub fn init(cx: &mut App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("escape", DismissMenu, Some(MENU_CONTEXT)),
        KeyBinding::new("down", SelectNextEntry, Some(PANEL_FIELD_CONTEXT)),
        KeyBinding::new("up", SelectPreviousEntry, Some(PANEL_FIELD_CONTEXT)),
        KeyBinding::new("tab", SelectNextTab, Some(PANEL_FIELD_CONTEXT)),
        KeyBinding::new("shift-tab", SelectPreviousTab, Some(PANEL_FIELD_CONTEXT)),
        KeyBinding::new("enter", ConfirmEntry, Some(PANEL_FIELD_CONTEXT)),
    ]);
}

use crate::primitives::{IconName, app_icon, icon};
use crate::theme::Theme;

/// One row of a menu.
pub enum MenuItem {
    Entry {
        label: SharedString,
        icon: Option<&'static str>,
        /// Draws a trailing check, for menus that present a current choice.
        selected: bool,
        /// Shown greyed and inert. Preferred over omitting the row when the
        /// action is temporarily unavailable, so the menu keeps a stable shape.
        disabled: bool,
        /// Optional keyboard shortcut displayed at the trailing edge.
        shortcut: Option<SharedString>,
        /// Use the destructive theme color while keeping the item interactive.
        destructive: bool,
        #[allow(clippy::type_complexity)]
        on_click: Rc<dyn Fn(&mut Window, &mut App)>,
    },
    /// A caller-drawn row, for choices that need more than a label — a badge, a
    /// secondary line, an inline swatch. Clickable when `on_click` is set.
    Custom {
        #[allow(clippy::type_complexity)]
        render: Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>,
        #[allow(clippy::type_complexity)]
        on_click: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    },
    /// A row that opens a side panel on hover, click, or the right arrow. The
    /// panel is caller-drawn so it can hold a search field or a long list; it
    /// closes the whole menu through the handle it is given when a choice is made.
    Submenu {
        label: SharedString,
        icon: Option<&'static str>,
        /// Current value shown before the chevron, e.g. the active filter.
        value: Option<SharedString>,
        #[allow(clippy::type_complexity)]
        panel: Rc<dyn Fn(&ContextMenuHandle, &mut Window, &mut App) -> AnyElement>,
    },
    /// A non-interactive caption grouping the rows beneath it.
    Header(SharedString),
    Separator,
}

impl MenuItem {
    pub fn new(
        label: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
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

    pub fn submenu(
        label: impl Into<SharedString>,
        panel: impl Fn(&ContextMenuHandle, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self::Submenu {
            label: label.into(),
            icon: None,
            value: None,
            panel: Rc::new(panel),
        }
    }

    pub fn value(mut self, text: impl Into<SharedString>) -> Self {
        if let Self::Submenu { value, .. } = &mut self {
            *value = Some(text.into());
        }
        self
    }

    /// A caller-drawn row. `render` runs on every frame the menu is open.
    pub fn custom(render: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> Self {
        Self::Custom {
            render: Rc::new(render),
            on_click: None,
        }
    }

    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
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
    pub fn shortcut(mut self, value: impl Into<SharedString>) -> Self {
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

    pub fn icon(mut self, path: &'static str) -> Self {
        match &mut self {
            Self::Entry { icon, .. } | Self::Submenu { icon, .. } => *icon = Some(path),
            _ => {}
        }
        self
    }

    fn is_focusable(&self) -> bool {
        match self {
            Self::Entry { disabled, .. } => !disabled,
            Self::Custom { on_click, .. } => on_click.is_some(),
            Self::Submenu { .. } => true,
            Self::Header(_) | Self::Separator => false,
        }
    }

    fn click_handler(self) -> Option<Rc<dyn Fn(&mut Window, &mut App)>> {
        match self {
            Self::Entry {
                disabled: false,
                on_click,
                ..
            } => Some(on_click),
            Self::Entry { disabled: true, .. } => None,
            Self::Custom { on_click, .. } => on_click,
            Self::Submenu { .. } | Self::Header(_) | Self::Separator => None,
        }
    }
}

/// Where an open menu is anchored, in window coordinates.
#[derive(Debug, Default)]
struct MenuState {
    open: Option<Point<Pixels>>,
    /// Keyboard cursor over focusable entries.
    highlighted: Option<usize>,
    /// A dropdown/popover trigger toggles its own surface on left click. The
    /// outside-click capture must leave that click alone so the later trigger
    /// handler can close it; a context-menu row has no such handler.
    trigger_click_toggles: bool,
    /// Index of the row whose submenu panel is open.
    submenu: Option<usize>,
}

/// Cross-frame state for one context menu. The owner keeps one per menu site.
#[derive(Clone)]
pub struct ContextMenuHandle {
    state: Rc<RefCell<MenuState>>,
    /// Stable focus identity shared by dropdown and keyboard context triggers.
    trigger_focus: FocusHandle,
    focus: FocusHandle,
    /// Scroll state of the menu's row list, shared across frames so keyboard
    /// navigation can keep the highlighted row in view.
    scroll: ScrollHandle,
    /// The trigger's bounds as of the last frame, so a dropdown can align under
    /// it. Recorded by a zero-cost canvas inside the trigger.
    trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Each submenu row's bounds as of the last frame, by item index, so its
    /// panel can sit beside it. Rows are rebuilt every frame, so they re-record.
    submenu_anchors: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    /// The open submenu panel's bounds, so a click inside it is not "outside"
    /// the card, and a pointer heading into it does not close it.
    submenu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Notified with the new open state whenever the menu toggles, in order.
    /// The composer's caret preservation is one of these; a site can add its
    /// own on top.
    #[allow(clippy::type_complexity)]
    on_toggle: Rc<[Rc<dyn Fn(bool, &mut Window, &mut App)>]>,
}

impl ContextMenuHandle {
    pub fn new(cx: &mut App) -> Self {
        Self {
            state: Rc::new(RefCell::new(MenuState::default())),
            trigger_focus: cx.focus_handle(),
            focus: cx.focus_handle(),
            scroll: ScrollHandle::default(),
            trigger_bounds: Rc::new(Cell::new(None)),
            submenu_anchors: Rc::new(RefCell::new(HashMap::new())),
            submenu_bounds: Rc::new(Cell::new(None)),
            on_toggle: Rc::from([]),
        }
    }

    /// Observe open/close transitions. Called only on an actual change, in the
    /// order the observers were added.
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        let mut handlers = self.on_toggle.to_vec();
        handlers.push(Rc::new(handler));
        self.on_toggle = Rc::from(handlers);
        self
    }

    fn notify_toggle(&self, open: bool, window: &mut Window, cx: &mut App) {
        for handler in self.on_toggle.iter() {
            handler(open, window, cx);
        }
    }

    pub fn is_open(&self) -> bool {
        self.state.borrow().open.is_some()
    }

    /// The card's focus handle, for content-focusing surfaces whose panel has
    /// no input of its own: focusing the card puts the menu key context on
    /// the dispatch path, which is what lets `escape` dismiss it.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// Keyboard cursor over a popover's own row list (the model picker).
    /// Shares the slot `MenuCard` uses for its entries; a popover never
    /// renders a `MenuCard`, so the two never contend. Reset on open/close
    /// with the rest of `MenuState`.
    pub fn highlighted(&self) -> Option<usize> {
        self.state.borrow().highlighted
    }

    pub fn set_highlighted(&self, highlighted: Option<usize>) {
        self.state.borrow_mut().highlighted = highlighted;
    }

    /// The scroll handle the row list tracks, so keyboard navigation can keep
    /// the highlighted row in view — the same handle `MenuCard` uses.
    pub fn scroll_handle(&self) -> ScrollHandle {
        self.scroll.clone()
    }

    pub fn scroll_to_item(&self, index: usize) {
        self.scroll.scroll_to_item(index);
    }

    /// Stable focus identity for a keyboard-operable menu trigger.
    pub fn trigger_focus_handle(&self) -> &FocusHandle {
        &self.trigger_focus
    }

    fn set_submenu(&self, index: Option<usize>, window: &mut Window) {
        let changed = {
            let mut state = self.state.borrow_mut();
            let changed = state.submenu != index;
            state.submenu = index;
            changed
        };
        if changed {
            if index.is_none() {
                self.submenu_bounds.set(None);
            }
            window.refresh();
        }
    }

    /// Close the submenu after a beat, unless the pointer has reached its panel
    /// or come back to a row that keeps it open. The delay is what lets the
    /// pointer cross a neighbouring row on its way to the panel.
    fn close_submenu_soon(&self, window: &mut Window, cx: &mut App) {
        if self.state.borrow().submenu.is_none() {
            return;
        }
        let handle = self.clone();
        window
            .spawn(cx, async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                let _ = cx.update(|window, _| {
                    let over_panel = handle
                        .submenu_bounds
                        .get()
                        .is_some_and(|bounds| bounds.contains(&window.mouse_position()));
                    let over_parent = handle.state.borrow().submenu.is_some_and(|index| {
                        handle
                            .submenu_anchors
                            .borrow()
                            .get(&index)
                            .is_some_and(|bounds| bounds.contains(&window.mouse_position()))
                    });
                    if !over_panel && !over_parent {
                        handle.set_submenu(None, window);
                    }
                });
            })
            .detach();
    }

    pub fn close(&self, window: &mut Window, cx: &mut App) {
        let was_open = {
            let mut state = self.state.borrow_mut();
            let was_open = state.open.is_some();
            state.open = None;
            state.highlighted = None;
            state.submenu = None;
            state.trigger_click_toggles = false;
            was_open
        };
        if was_open {
            self.notify_toggle(false, window, cx);
        }
    }

    /// Dismiss for a mouse down outside the card, except a left click on a
    /// dropdown/popover trigger: its own bubble-phase handler is the toggle,
    /// and it runs after this capture-phase listener. Closing here first would
    /// make that handler see a closed menu and reopen it.
    fn dismiss_on_down_out(&self, event: &MouseDownEvent, window: &mut Window, cx: &mut App) {
        let on_toggling_trigger = self.state.borrow().trigger_click_toggles
            && event.button == MouseButton::Left
            && self
                .trigger_bounds
                .get()
                .is_some_and(|bounds| bounds.contains(&event.position));
        if on_toggling_trigger {
            return;
        }
        if self.submenu_bounds.get().is_some_and(|bounds| {
            self.state.borrow().submenu.is_some() && bounds.contains(&event.position)
        }) {
            return;
        }
        self.close(window, cx);
        window.refresh();
    }

    fn open_at(
        &self,
        position: Point<Pixels>,
        trigger_click_toggles: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let was_open = {
            let mut state = self.state.borrow_mut();
            let was_open = state.open.is_some();
            state.open = Some(position);
            state.highlighted = None;
            state.submenu = None;
            state.trigger_click_toggles = trigger_click_toggles;
            was_open
        };
        if !was_open {
            self.notify_toggle(true, window, cx);
        }
    }
}

/// Whether the opened surface takes focus itself.
///
/// A [`MenuCard`] tracks the handle's focus and needs it to see arrow keys. A
/// [`PopoverCard`] does not track it, so focusing the handle would detach focus
/// from the window's dispatch tree — and blur whatever the panel's content
/// focused for itself, such as a search field.
#[derive(Clone, Copy, Eq, PartialEq)]
enum SurfaceFocus {
    Card,
    Content,
}

/// Open at `position`, handing focus to the card when it owns focus.
///
/// The card is deferred, so its focus handle joins the dispatch tree only after
/// the deferred draw. Focusing before then is a silent no-op that leaves the
/// menu unable to see a keystroke — hence the two-frame wait, matching Zed.
fn open_menu(
    handle: &ContextMenuHandle,
    position: Point<Pixels>,
    focus_target: SurfaceFocus,
    trigger_click_toggles: bool,
    window: &mut Window,
    cx: &mut App,
) {
    // Runs the toggle observers, which is where a content-focusing surface
    // schedules its own focus. Ours is scheduled after, so it would win — only
    // request it when the card is what should end up focused.
    handle.open_at(position, trigger_click_toggles, window, cx);
    if focus_target == SurfaceFocus::Card {
        let focus = handle.focus.clone();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| window.focus(&focus, cx));
        });
    }
    window.refresh();
}

/// A zero-cost canvas that records its parent's bounds into the handle.
///
/// `inset_0` rather than `size_full`: an absolutely positioned child sizes
/// against its containing block, so `size_full` inside a padded trigger reports
/// the *content* box and the menu ends up indented by the trigger's padding.
fn trigger_bounds_probe(handle: &ContextMenuHandle) -> impl IntoElement {
    let bounds = handle.trigger_bounds.clone();
    canvas(
        move |probe: Bounds<Pixels>, _, _| bounds.set(Some(probe)),
        |_, _, _, _| (),
    )
    .absolute()
    .inset_0()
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

    fn from_sides(above: bool, right_aligned: bool) -> Self {
        match (above, right_aligned) {
            (false, false) => Self::BelowLeft,
            (false, true) => Self::BelowRight,
            (true, false) => Self::AboveLeft,
            (true, true) => Self::AboveRight,
        }
    }

    /// The point on the trigger the card's corner attaches to.
    fn anchor_point(self, bounds: gpui::Bounds<Pixels>, gap: Pixels) -> Point<Pixels> {
        let x = if self.right_aligned() {
            bounds.right()
        } else {
            bounds.left()
        };
        let y = if self.above() {
            bounds.top() - gap
        } else {
            bounds.bottom() + gap
        };
        Point::new(x, y)
    }
}

/// Final placement for an anchored surface after `flip` and `shift`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FloatingPlacement {
    bounds: Bounds<Pixels>,
    align: MenuAlign,
}

/// Resolve a trigger-aware placement using Floating UI's core policy:
///
/// 1. Keep the requested vertical side while it fits.
/// 2. Flip to the opposite side when it fits better.
/// 3. Try the opposite horizontal alignment, then shift inside the viewport.
///
/// Unlike GPUI's point-based anchor switching, a vertical flip uses the
/// trigger's opposite edge, so the card never lands across the trigger merely
/// because the preferred side ran out of room.
fn resolve_floating_placement(
    trigger: Bounds<Pixels>,
    surface_size: Size<Pixels>,
    viewport: Bounds<Pixels>,
    preferred: MenuAlign,
    gap: Pixels,
    margin: Pixels,
) -> FloatingPlacement {
    let viewport_left = f32::from(viewport.left() + margin);
    let viewport_right = f32::from(viewport.right() - margin);
    let viewport_top = f32::from(viewport.top() + margin);
    let viewport_bottom = f32::from(viewport.bottom() - margin);
    let trigger_left = f32::from(trigger.left());
    let trigger_right = f32::from(trigger.right());
    let trigger_top = f32::from(trigger.top());
    let trigger_bottom = f32::from(trigger.bottom());
    let width = f32::from(surface_size.width);
    let height = f32::from(surface_size.height);
    let gap = f32::from(gap);

    let above_space = (trigger_top - gap - viewport_top).max(0.0);
    let below_space = (viewport_bottom - trigger_bottom - gap).max(0.0);
    let preferred_above = preferred.above();
    let preferred_space = if preferred_above {
        above_space
    } else {
        below_space
    };
    let opposite_space = if preferred_above {
        below_space
    } else {
        above_space
    };
    let above = if height <= preferred_space || preferred_space >= opposite_space {
        preferred_above
    } else {
        !preferred_above
    };

    let left_aligned_x = trigger_left;
    let right_aligned_x = trigger_right - width;
    let overflow = |x: f32| (viewport_left - x).max(0.0) + (x + width - viewport_right).max(0.0);
    let preferred_right = preferred.right_aligned();
    let preferred_x = if preferred_right {
        right_aligned_x
    } else {
        left_aligned_x
    };
    let opposite_x = if preferred_right {
        left_aligned_x
    } else {
        right_aligned_x
    };
    let right_aligned = if overflow(preferred_x) <= overflow(opposite_x) {
        preferred_right
    } else {
        !preferred_right
    };
    let mut x = if right_aligned {
        right_aligned_x
    } else {
        left_aligned_x
    };
    let mut y = if above {
        trigger_top - gap - height
    } else {
        trigger_bottom + gap
    };

    // `shift`: keep the chosen side and alignment, moving only enough to stay
    // inside the viewport. If a card is larger than the usable viewport, pin
    // it to the leading edge; a caller can then constrain its own contents.
    let usable_width = (viewport_right - viewport_left).max(0.0);
    if width <= usable_width {
        x = x.clamp(viewport_left, viewport_right - width);
    } else {
        x = viewport_left;
    }
    let usable_height = (viewport_bottom - viewport_top).max(0.0);
    if height <= usable_height {
        y = y.clamp(viewport_top, viewport_bottom - height);
    } else {
        y = viewport_top;
    }

    FloatingPlacement {
        bounds: Bounds::new(Point::new(px(x), px(y)), surface_size),
        align: MenuAlign::from_sides(above, right_aligned),
    }
}

/// A measured, trigger-aware deferred surface. This mirrors GPUI's
/// `Anchored` element lifecycle, but resolves placement from the trigger's
/// rectangle instead of a single point so vertical flips remain attached to
/// the correct edge.
pub(crate) struct FloatingSurface {
    child: AnyElement,
    trigger: Bounds<Pixels>,
    preferred: MenuAlign,
    gap: Pixels,
    margin: Pixels,
    /// Place beside the trigger (a submenu) instead of under or over it.
    side: bool,
}

pub(crate) struct FloatingSurfaceState {
    child_layout_id: LayoutId,
}

impl FloatingSurface {
    pub(crate) fn new(
        child: AnyElement,
        trigger: Bounds<Pixels>,
        preferred: MenuAlign,
        gap: Pixels,
        margin: Pixels,
    ) -> Self {
        Self {
            child,
            trigger,
            preferred,
            gap,
            margin,
            side: false,
        }
    }

    fn beside(mut self) -> Self {
        self.side = true;
        self
    }
}

/// A submenu panel: to the right of its row, or to the left when the right
/// edge has no room, with its top level with the row's.
fn resolve_side_placement(
    row: Bounds<Pixels>,
    surface_size: Size<Pixels>,
    viewport: Bounds<Pixels>,
    gap: Pixels,
    margin: Pixels,
) -> Bounds<Pixels> {
    let left = f32::from(viewport.left() + margin);
    let right = f32::from(viewport.right() - margin);
    let top = f32::from(viewport.top() + margin);
    let bottom = f32::from(viewport.bottom() - margin);
    let width = f32::from(surface_size.width);
    let height = f32::from(surface_size.height);
    let gap = f32::from(gap);

    let right_x = f32::from(row.right()) + gap;
    let left_x = f32::from(row.left()) - gap - width;
    let x = if right_x + width <= right || left_x < left {
        right_x
    } else {
        left_x
    };
    // The card's own padding sits above the first row, so back up by it to
    // line the panel's first row up with this one.
    let y = f32::from(row.top()) - 4.0;
    let x = if width <= right - left {
        x.clamp(left, right - width)
    } else {
        left
    };
    let y = if height <= bottom - top {
        y.clamp(top, bottom - height)
    } else {
        top
    };
    Bounds::new(Point::new(px(x), px(y)), surface_size)
}

impl Element for FloatingSurface {
    type RequestLayoutState = FloatingSurfaceState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let child_layout_id = self.child.request_layout(window, cx);
        let layout_id = window.request_layout(
            Style {
                position: Position::Absolute,
                display: Display::Flex,
                ..Style::default()
            },
            [child_layout_id],
            cx,
        );
        (layout_id, FloatingSurfaceState { child_layout_id })
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let surface_size = window.layout_bounds(request_layout.child_layout_id).size;
        let viewport = Bounds::new(Point::default(), window.viewport_size());
        let margin = self.margin + window.client_inset().unwrap_or(px(0.0));
        let placed = if self.side {
            resolve_side_placement(self.trigger, surface_size, viewport, self.gap, margin)
        } else {
            resolve_floating_placement(
                self.trigger,
                surface_size,
                viewport,
                self.preferred,
                self.gap,
                margin,
            )
            .bounds
        };
        let offset = placed.origin - bounds.origin;
        let offset = Point::new(offset.x.round(), offset.y.round());
        window.with_element_offset(offset, |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// A dropdown menu anchored under its trigger, toggled by a left click.
///
/// Unlike a context menu it aligns to the trigger rather than the pointer, so
/// the handle carries the trigger's last-known bounds. Those are a frame old,
/// which is invisible in practice: a trigger does not move between the click
/// and the menu appearing.
pub fn dropdown_menu<E>(
    trigger: E,
    id: impl Into<ElementId>,
    handle: &ContextMenuHandle,
    align: MenuAlign,
    items: impl Fn(&mut App) -> Vec<MenuItem> + 'static,
) -> AnyElement
where
    E: ParentElement + Styled + InteractiveElement + IntoElement + 'static,
{
    dropdown_menu_inner(trigger, id, handle, align, None, items)
}

pub fn dropdown_menu_with_min_width<E>(
    trigger: E,
    id: impl Into<ElementId>,
    handle: &ContextMenuHandle,
    align: MenuAlign,
    min_width: Pixels,
    items: impl Fn(&mut App) -> Vec<MenuItem> + 'static,
) -> AnyElement
where
    E: ParentElement + Styled + InteractiveElement + IntoElement + 'static,
{
    dropdown_menu_inner(trigger, id, handle, align, Some(min_width), items)
}

fn dropdown_menu_inner<E>(
    trigger: E,
    id: impl Into<ElementId>,
    handle: &ContextMenuHandle,
    align: MenuAlign,
    min_width: Option<Pixels>,
    items: impl Fn(&mut App) -> Vec<MenuItem> + 'static,
) -> AnyElement
where
    E: ParentElement + Styled + InteractiveElement + IntoElement + 'static,
{
    let id: ElementId = id.into();
    let items = Rc::new(items);
    anchored_surface(trigger, handle, align, SurfaceFocus::Card, move |handle| {
        MenuCard {
            id: id.clone(),
            handle: handle.clone(),
            items: items.clone(),
            context_style: true,
            min_width,
        }
        .into_any_element()
    })
}

/// A dropdown-anchored panel holding arbitrary content.
///
/// Same trigger, anchoring and dismissal as [`dropdown_menu`], but the card
/// draws no chrome — the content owns its own surface — and it does not take
/// focus, so a search field inside can. Escape still works: the card declares
/// the menu key context, and key dispatch walks up to it from the focused
/// descendant.
pub fn popover<E>(
    trigger: E,
    handle: &ContextMenuHandle,
    align: MenuAlign,
    content: impl Fn(&ContextMenuHandle, &mut Window, &mut App) -> AnyElement + 'static,
) -> AnyElement
where
    E: ParentElement + Styled + InteractiveElement + IntoElement + 'static,
{
    let content = Rc::new(content);
    anchored_surface(
        trigger,
        handle,
        align,
        SurfaceFocus::Content,
        move |handle| {
            PopoverCard {
                handle: handle.clone(),
                content: content.clone(),
            }
            .into_any_element()
        },
    )
}

/// Toggle a [`dropdown_menu`] as if its trigger were clicked, for keyboard shortcuts.
pub fn toggle_dropdown(
    handle: &ContextMenuHandle,
    align: MenuAlign,
    window: &mut Window,
    cx: &mut App,
) {
    if handle.is_open() {
        handle.close(window, cx);
        window.refresh();
        return;
    }
    let Some(anchor) = handle
        .trigger_bounds
        .get()
        .map(|bounds| align.anchor_point(bounds, px(TRIGGER_GAP)))
    else {
        return;
    };
    open_menu(handle, anchor, SurfaceFocus::Card, true, window, cx);
}

/// Toggle a [`popover`] as if its trigger were clicked, for keyboard shortcuts.
///
/// Anchors to the trigger's last recorded bounds, so it no-ops until the
/// trigger has drawn at least once. The handle's toggle observers may update
/// the owning entity, so a caller holding that entity's lease must defer this.
pub fn toggle_popover(
    handle: &ContextMenuHandle,
    align: MenuAlign,
    window: &mut Window,
    cx: &mut App,
) {
    if handle.is_open() {
        handle.close(window, cx);
        window.refresh();
        return;
    }
    let Some(anchor) = handle
        .trigger_bounds
        .get()
        .map(|bounds| align.anchor_point(bounds, px(TRIGGER_GAP)))
    else {
        return;
    };
    open_menu(handle, anchor, SurfaceFocus::Content, true, window, cx);
}

/// The shared half of both dropdown surfaces: a trigger that records its bounds
/// and toggles the handle, plus the open card deferred and anchored to it.
fn anchored_surface<E>(
    trigger: E,
    handle: &ContextMenuHandle,
    align: MenuAlign,
    focus_target: SurfaceFocus,
    card: impl Fn(&ContextMenuHandle) -> AnyElement + 'static,
) -> AnyElement
where
    E: ParentElement + Styled + InteractiveElement + IntoElement + 'static,
{
    let open_at = handle.state.borrow().open;
    let toggle_handle = handle.clone();
    let key_handle = handle.clone();

    let trigger = trigger
        .relative()
        .track_focus(&handle.trigger_focus)
        .tab_index(0)
        .child(trigger_bounds_probe(handle))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            toggle_anchored_surface(&toggle_handle, align, focus_target, window, cx);
            cx.stop_propagation();
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if key_handle.trigger_focus.is_focused(window)
                && matches!(event.keystroke.key.as_str(), "enter" | "space")
            {
                toggle_anchored_surface(&key_handle, align, focus_target, window, cx);
                cx.stop_propagation();
            }
        });

    let Some(position) = open_at else {
        return trigger.into_any_element();
    };
    let trigger_bounds = handle
        .trigger_bounds
        .get()
        .unwrap_or_else(|| Bounds::new(position, Size::default()));

    trigger
        .child(
            deferred(FloatingSurface::new(
                card(handle),
                trigger_bounds,
                align,
                px(TRIGGER_GAP),
                px(8.0),
            ))
            // Menus must paint above embedded/native browser surfaces.
            .with_priority(100),
        )
        .into_any_element()
}

fn toggle_anchored_surface(
    handle: &ContextMenuHandle,
    align: MenuAlign,
    focus_target: SurfaceFocus,
    window: &mut Window,
    cx: &mut App,
) {
    if handle.is_open() {
        handle.close(window, cx);
        window.refresh();
        return;
    }
    let anchor = handle
        .trigger_bounds
        .get()
        .map(|bounds| align.anchor_point(bounds, px(TRIGGER_GAP)))
        .unwrap_or_else(|| window.mouse_position());
    open_menu(handle, anchor, focus_target, true, window, cx);
}

/// A chrome-less card: dismissal and the menu key context, nothing else.
#[derive(IntoElement)]
struct PopoverCard {
    handle: ContextMenuHandle,
    #[allow(clippy::type_complexity)]
    content: Rc<dyn Fn(&ContextMenuHandle, &mut Window, &mut App) -> AnyElement>,
}

impl RenderOnce for PopoverCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let body = (self.content)(&self.handle, window, cx);
        div()
            .occlude()
            .key_context(MENU_CONTEXT)
            .on_action({
                let handle = self.handle.clone();
                move |_: &DismissMenu, window, cx| {
                    handle.close(window, cx);
                    window.refresh();
                }
            })
            .on_mouse_down_out({
                let handle = self.handle;
                move |event, window, cx| handle.dismiss_on_down_out(event, window, cx)
            })
            .child(body)
    }
}

/// Attach a context menu to `element`.
///
/// `items` is called only when the menu opens, so building the item list — which
/// may capture message content or run availability checks — never costs
/// anything on an ordinary frame.
pub fn context_menu<E>(
    element: E,
    id: impl Into<ElementId>,
    handle: &ContextMenuHandle,
    items: impl Fn(&mut App) -> Vec<MenuItem> + 'static,
) -> AnyElement
where
    E: ParentElement + Styled + InteractiveElement + IntoElement + 'static,
{
    context_menu_where(element, id, handle, |_| true, items)
}

/// [`context_menu`] that only opens when `hit` accepts the pointer position,
/// for elements where just part of the surface (one link in a paragraph) has a menu.
pub fn context_menu_where<E>(
    element: E,
    id: impl Into<ElementId>,
    handle: &ContextMenuHandle,
    hit: impl Fn(Point<Pixels>) -> bool + 'static,
    items: impl Fn(&mut App) -> Vec<MenuItem> + 'static,
) -> AnyElement
where
    E: ParentElement + Styled + InteractiveElement + IntoElement + 'static,
{
    let id: ElementId = id.into();
    let open_at = handle.state.borrow().open;
    let handle_for_down = handle.clone();

    let element = element
        .relative()
        .child(trigger_bounds_probe(handle))
        .on_mouse_down(
            MouseButton::Right,
            move |event: &MouseDownEvent, window, cx| {
                if !hit(event.position) {
                    return;
                }
                open_menu(
                    &handle_for_down,
                    event.position,
                    SurfaceFocus::Card,
                    false,
                    window,
                    cx,
                );
                cx.stop_propagation();
                window.prevent_default();
            },
        );

    let Some(position) = open_at else {
        return element.into_any_element();
    };

    element
        .child(
            deferred(
                anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(8.0))
                    .child(MenuCard {
                        id,
                        handle: handle.clone(),
                        items: Rc::new(items),
                        context_style: true,
                        min_width: None,
                    }),
            )
            // Menus must paint above hover cards and embedded/native surfaces.
            .with_priority(100),
        )
        .into_any_element()
}

#[derive(IntoElement)]
struct MenuCard {
    id: ElementId,
    handle: ContextMenuHandle,
    #[allow(clippy::type_complexity)]
    items: Rc<dyn Fn(&mut App) -> Vec<MenuItem>>,
    /// Context menus use the larger, native-looking surface from the desktop
    /// design; dropdowns keep the compact picker geometry.
    context_style: bool,
    min_width: Option<Pixels>,
}

impl RenderOnce for MenuCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let _ = window;
        let items = (self.items)(cx);
        let focusable = focusable_indexes(&items);
        let highlighted = self.handle.state.borrow().highlighted;
        let context_style = self.context_style;

        let card = div()
            .id(self.id)
            .occlude()
            .track_focus(&self.handle.focus)
            .key_context(MENU_CONTEXT)
            .on_action({
                let handle = self.handle.clone();
                move |_: &DismissMenu, window, cx| {
                    handle.close(window, cx);
                    window.refresh();
                }
            })
            .on_mouse_down_out({
                let handle = self.handle.clone();
                move |event, window, cx| handle.dismiss_on_down_out(event, window, cx)
            })
            .min_w(
                self.min_width
                    .unwrap_or_else(|| px(if context_style { 200.0 } else { 176.0 })),
            )
            .max_w(px(if context_style { 300.0 } else { 320.0 }))
            .py(px(4.0))
            .rounded(px(if context_style { 10.0 } else { 9.0 }))
            .border_1()
            .border_color(theme.border_strong)
            .bg(if context_style {
                theme.menu
            } else {
                theme.raised
            })
            .shadow_lg()
            .flex()
            .flex_col()
            .on_key_down({
                let handle = self.handle.clone();
                let items = self.items.clone();
                move |event: &KeyDownEvent, window, cx| {
                    on_menu_key(&handle, &focusable, &items, event, window, cx);
                }
            });

        // The rows scroll once they outgrow roughly seven entries — a long
        // repo or branch list used to overflow the window edge instead.
        // One card renders at a time, so a fixed id is enough for the
        // stateful scroll div. The handle is shared with the keyboard
        // handler so arrow keys keep the highlighted row in view.
        let mut list = div()
            .id("menu-scroll-list")
            .overflow_y_scroll()
            .track_scroll(&self.handle.scroll)
            .flex()
            .flex_col()
            .max_h(px(if context_style { 260.0 } else { 190.0 }));

        for (index, item) in items.into_iter().enumerate() {
            list = list.child(match item {
                MenuItem::Separator => div()
                    .flex_none()
                    .my(px(if context_style { 6.0 } else { 4.0 }))
                    .mx(px(if context_style { 0.0 } else { 6.0 }))
                    .h(px(1.0))
                    .bg(theme.border)
                    .into_any_element(),
                MenuItem::Header(label) => div()
                    .px(px(10.0))
                    .pt(px(6.0))
                    .pb(px(2.0))
                    .text_size(px(10.0))
                    .line_height(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text_tertiary)
                    .child(label)
                    .into_any_element(),
                MenuItem::Entry {
                    label,
                    icon: item_icon,
                    selected,
                    disabled,
                    shortcut,
                    destructive,
                    on_click,
                } => {
                    let color = if disabled {
                        theme.text_ghost
                    } else if destructive {
                        theme.danger
                    } else if selected {
                        theme.text
                    } else {
                        theme.text_secondary
                    };
                    row(
                        index,
                        highlighted == Some(index),
                        &theme,
                        self.handle.clone(),
                        context_style,
                        (!disabled).then_some(on_click),
                    )
                    .text_color(color)
                    .on_hover({
                        let handle = self.handle.clone();
                        move |hovered, window, cx| {
                            if *hovered {
                                handle.close_submenu_soon(window, cx);
                            }
                        }
                    })
                    .when(selected, |element| element.font_weight(FontWeight::MEDIUM))
                    .when_some(item_icon, |element, path| {
                        element.child(icon(path, if context_style { 14.0 } else { 12.0 }, color))
                    })
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .when_some(shortcut, |element, shortcut| {
                        element.child(
                            div()
                                .flex_none()
                                .text_size(px(if context_style { 13.0 } else { 10.0 }))
                                .text_color(theme.text_tertiary)
                                .child(shortcut),
                        )
                    })
                    .when(selected, |element| {
                        element.child(app_icon(IconName::Check, 11.0, theme.text_tertiary))
                    })
                    .into_any_element()
                }
                MenuItem::Submenu {
                    label,
                    icon: item_icon,
                    value,
                    panel,
                } => {
                    let is_open = self.handle.state.borrow().submenu == Some(index);
                    let anchor = self.handle.submenu_anchors.borrow().get(&index).copied();
                    let color = if is_open {
                        theme.text
                    } else {
                        theme.text_secondary
                    };
                    let probe = {
                        let anchors = self.handle.submenu_anchors.clone();
                        canvas(
                            move |bounds: Bounds<Pixels>, _, _| {
                                anchors.borrow_mut().insert(index, bounds);
                            },
                            |_, _, _, _| (),
                        )
                        .absolute()
                        .inset_0()
                    };
                    let panel_element = is_open.then_some(anchor).flatten().map(|anchor| {
                        let body = panel(&self.handle, window, cx);
                        let bounds_cell = self.handle.submenu_bounds.clone();
                        let probe = canvas(
                            move |bounds: Bounds<Pixels>, _, _| bounds_cell.set(Some(bounds)),
                            |_, _, _, _| (),
                        )
                        .absolute()
                        .inset_0();
                        let on_leave = self.handle.clone();
                        deferred(
                            FloatingSurface::new(
                                div()
                                    .id(("submenu-panel", index))
                                    .relative()
                                    .occlude()
                                    .on_hover(move |hovered, window, cx| {
                                        if !*hovered {
                                            on_leave.close_submenu_soon(window, cx);
                                        }
                                    })
                                    .child(probe)
                                    .child(body)
                                    .into_any_element(),
                                anchor,
                                MenuAlign::BelowLeft,
                                px(2.0),
                                px(8.0),
                            )
                            .beside(),
                        )
                        .with_priority(100)
                    });
                    let handle = self.handle.clone();
                    row(
                        index,
                        highlighted == Some(index) || is_open,
                        &theme,
                        self.handle.clone(),
                        context_style,
                        None,
                    )
                    .relative()
                    .cursor_default()
                    .hover({
                        let hover = theme.overlay;
                        move |element| element.bg(hover)
                    })
                    .text_color(color)
                    .on_hover({
                        let handle = handle.clone();
                        move |hovered, window, _cx| {
                            if *hovered {
                                handle.set_submenu(Some(index), window);
                            }
                        }
                    })
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        handle.set_submenu(Some(index), window);
                        cx.stop_propagation();
                    })
                    .child(probe)
                    .when_some(item_icon, |element, path| {
                        element.child(icon(path, if context_style { 14.0 } else { 12.0 }, color))
                    })
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .when_some(value, |element, value| {
                        element.child(
                            div()
                                .flex_none()
                                .max_w(px(90.0))
                                .truncate()
                                .text_size(px(if context_style { 12.0 } else { 10.5 }))
                                .text_color(theme.accent)
                                .child(value),
                        )
                    })
                    .child(app_icon(IconName::ChevronRight, 11.0, theme.text_tertiary))
                    .children(panel_element)
                    .into_any_element()
                }
                MenuItem::Custom { render, on_click } => {
                    let body = render(window, cx);
                    match on_click {
                        Some(on_click) => row(
                            index,
                            highlighted == Some(index),
                            &theme,
                            self.handle.clone(),
                            context_style,
                            Some(on_click),
                        )
                        .child(body)
                        .into_any_element(),
                        // Non-interactive rows still need the row's insets so
                        // they line up with the entries around them.
                        None => div().mx(px(4.0)).px(px(8.0)).child(body).into_any_element(),
                    }
                }
            });
        }
        card.child(list)
    }
}

/// The shared row: consistent insets, plus hover, keyboard highlight and
/// close-then-act when it has a handler. A `None` handler renders the same
/// geometry inert, which is how a disabled entry keeps the menu's shape.
fn row(
    index: usize,
    highlighted: bool,
    theme: &Theme,
    handle: ContextMenuHandle,
    context_style: bool,
    on_click: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
) -> gpui::Stateful<gpui::Div> {
    let hover = theme.overlay;
    let highlight = theme.overlay_strong;
    div()
        .id(index)
        .mx(px(4.0))
        .px(px(if context_style { 12.0 } else { 8.0 }))
        .min_h(px(if context_style { 30.0 } else { 26.0 }))
        .rounded(px(if context_style { 7.0 } else { 6.0 }))
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(px(if context_style { 13.0 } else { 11.5 }))
        .line_height(px(15.0))
        .when(highlighted, |element| element.bg(highlight))
        .when_some(on_click, |element, on_click| {
            element
                .cursor_default()
                .hover(move |element| element.bg(hover))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    handle.close(window, cx);
                    on_click(window, cx);
                    window.refresh();
                })
        })
}

fn focusable_indexes(items: &[MenuItem]) -> Rc<[usize]> {
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.is_focusable())
        .map(|(index, _)| index)
        .collect()
}

/// The next highlighted item index for a navigation key, wrapping at both ends.
/// `current` and the result are indexes into the *item list*, not into
/// `focusable`. `None` means the key does not navigate.
fn next_highlight(focusable: &[usize], current: Option<usize>, key: &str) -> Option<usize> {
    if focusable.is_empty() {
        return None;
    }
    let position =
        current.and_then(|item| focusable.iter().position(|candidate| *candidate == item));
    let next = match key {
        "down" => position.map_or(0, |index| (index + 1) % focusable.len()),
        "up" => position.map_or(focusable.len() - 1, |index| {
            (index + focusable.len() - 1) % focusable.len()
        }),
        "home" => 0,
        "end" => focusable.len() - 1,
        _ => return None,
    };
    Some(focusable[next])
}

fn on_menu_key(
    handle: &ContextMenuHandle,
    focusable: &[usize],
    items: &Rc<dyn Fn(&mut App) -> Vec<MenuItem>>,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let key = event.keystroke.key.as_str();
    if key == "escape" {
        handle.close(window, cx);
        window.refresh();
        cx.stop_propagation();
        return;
    }
    if focusable.is_empty() {
        return;
    }

    let current = handle.state.borrow().highlighted;
    let submenu_open = handle.state.borrow().submenu;
    if key == "left" && submenu_open.is_some() {
        handle.set_submenu(None, window);
        cx.stop_propagation();
        return;
    }
    if key == "right"
        && let Some(index) = current
        && matches!(items(cx).get(index), Some(MenuItem::Submenu { .. }))
    {
        handle.set_submenu(Some(index), window);
        cx.stop_propagation();
        return;
    }
    // With a panel open its own content (a find box, a list) owns up and down.
    if submenu_open.is_some() {
        return;
    }
    if let Some(next) = next_highlight(focusable, current, key) {
        handle.state.borrow_mut().highlighted = Some(next);
        // Keep the new highlight inside the scroll viewport; applied at the
        // next paint against the shared scroll handle.
        handle.scroll.scroll_to_item(next);
        window.refresh();
        cx.stop_propagation();
        return;
    }

    if matches!(key, "enter" | "space") {
        cx.stop_propagation();
        let Some(highlighted) = handle.state.borrow().highlighted else {
            return;
        };
        if matches!(items(cx).get(highlighted), Some(MenuItem::Submenu { .. })) {
            handle.set_submenu(Some(highlighted), window);
            return;
        }
        // Rebuild to reach the entry's closure: the item list is intentionally
        // not retained between frames.
        let activated = items(cx)
            .into_iter()
            .nth(highlighted)
            .and_then(MenuItem::click_handler);
        if let Some(on_click) = activated {
            handle.close(window, cx);
            on_click(window, cx);
            window.refresh();
        }
    }
}
