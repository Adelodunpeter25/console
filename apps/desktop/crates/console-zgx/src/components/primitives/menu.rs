//! Context menus and dropdown menus.
//!
//! Both share one card and one dismissal model; they differ only in where they
//! anchor — a context menu at the pointer, a dropdown under its trigger.
//!
//! In GPUI a menu was built lazily and rendered through `deferred(anchored(..))`
//! so it escaped its row's clipping, with its own focus contexts and key
//! bindings. zgx owns all of that in its menu and popover portals: an open
//! signal drives the surface, the portal anchors, flips and clamps it, and the
//! item list is only built when the menu opens.

use std::rc::Rc;

use zgx::{
    compose::{
        Context, ContextMenuEvent, Placement, PlacementEdge as Edge, PlacementSide as Side, View,
        prelude::*,
    },
    reactive::Signal,
    theme::{tok, token},
};

use crate::icons::{IconName, app_icon};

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

    pub fn from_signal(open: Signal<bool>) -> Self {
        Self { open }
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
            side: if self.above() {
                Side::Top
            } else {
                Side::Bottom
            },
            align: if self.right_aligned() {
                Edge::End
            } else {
                Edge::Start
            },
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
                let color = if destructive {
                    token("console.badge")
                } else {
                    token("console.text")
                };
                let mut row = row()
                    .h(30.)
                    .px(9.)
                    .rounded(6.)
                    .items_center()
                    .gap(8.)
                    .text_size(12.5)
                    .text_color(color)
                    .hover(|s| s.bg(token("console.overlay_strong")));
                if selected {
                    row = row.child(app_icon(IconName::Check, 12.).text_color(color));
                } else if let Some(icon) = icon {
                    row = row.child(app_icon(icon, 12.).text_color(color));
                }
                row = row.child(text(label).grow().min_w(0.).truncate().text_color(color));
                if let Some(shortcut) = shortcut {
                    row = row.child(
                        text(shortcut)
                            .shrink_0()
                            .text_size(11.)
                            .text_color(token("console.text_ghost")),
                    );
                }
                if disabled {
                    row = row.opacity(0.5);
                } else {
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

pub fn menu_items_view(items: Vec<MenuItem>) -> View {
    column()
        .min_w(210.)
        .max_w(340.)
        .p(4.)
        .rounded(9.)
        .border(1.)
        .border_color(tok::BORDER_STRONG)
        .bg(token("console.raised"))
        .shadow(tok::SHADOW_LG)
        .text_color(token("console.text"))
        .children(items_into_views(items))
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
pub fn context_menu(element: View, items: impl Fn() -> Vec<MenuItem> + 'static) -> View {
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
