//! Window layout components ported from the GPUI console-ui `layout` module:
//! the title bar, the forwarded-ports popover, the sidebar loading-state
//! model, and the client-side window decoration frame.
//!
//! Adaptations for zgx:
//! - callbacks are plain `Rc<dyn Fn()>` closures (zgx `on_click` carries no
//!   window or app context);
//! - the ports popover is a zgx `popover` driven by a `Signal<bool>` the
//!   caller owns, instead of GPUI's context-menu handle;
//! - window chrome loses GPUI's `Window` decoration queries: tiling, the
//!   button layout and the minimize/maximize/close actions arrive as
//!   parameters, and resize edges report through a callback;
//! - theme gaps: the console theme has no `warning` or `danger` tokens, so
//!   warning/danger draws use `console.badge` and the danger-soft hover uses
//!   `console.overlay_strong`.

#![allow(dead_code)]

use std::rc::Rc;

mod group_header;
mod item_row;
mod ports_popover;
mod session_card;
mod session_item;
mod sidebar;
mod sidebar_loading;
mod title_bar;
mod window_chrome;

pub use group_header::*;
pub use item_row::*;
pub use ports_popover::*;
pub use session_card::*;
pub use session_item::*;
pub use sidebar::*;
pub use sidebar_loading::*;
pub use title_bar::*;
pub use window_chrome::*;

/// A parameterless user action.
pub type Action = Rc<dyn Fn() + 'static>;
/// A user action carrying one value.
pub type Action1<T> = Rc<dyn Fn(T) + 'static>;

/// The unified window title bar's height, matching the GPUI
/// `theme::TITLEBAR_HEIGHT`.
pub const TITLEBAR_HEIGHT: f32 = 40.0;
