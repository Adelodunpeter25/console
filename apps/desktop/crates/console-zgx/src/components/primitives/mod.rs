//! UI primitives ported from GPUI `console-ui/src/primitives/`.
//!
//! One module per GPUI source file, re-exported flat so callers keep writing
//! `components::primitives::icon(..)`. The grammar changes, the component
//! names, metrics and layout stay the same. Where a GPUI capability has no
//! zgx counterpart, the port follows zgx's own idiom and the gap is called
//! out on the item:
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

pub mod animations;
pub mod file_icons;
pub mod icons;
pub mod menu;
pub mod motion;
pub mod ring;
pub mod scrollbar;
pub mod text_field;
pub mod tooltip;
pub mod transparency;

pub use animations::*;
pub use file_icons::*;
pub use icons::*;
pub use menu::*;
pub use motion::*;
pub use ring::*;
pub use scrollbar::*;
pub use text_field::*;
pub use tooltip::*;
pub use transparency::*;

use zgx::theme::{ColorToken, TokenId};

/// A colour token from its interned id (`tok::…` or `token("…")`), for places
/// that hand colours around as values.
pub(super) fn ct(id: TokenId) -> ColorToken {
    ColorToken(id)
}
