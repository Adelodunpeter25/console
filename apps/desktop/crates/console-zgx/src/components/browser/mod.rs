//! Embedded browser surface for Console desktop, ported from GPUI
//! `console-ui/src/browser/`.
//!
//! Provides a browser tab with navigation toolbar, omnibox address
//! resolution, in-process history suggestions, and the page host itself.
//!
//! Not ported (see the thread summary): the annotation popover and element
//! screenshots (they need the GPUI composer input and native snapshot
//! plumbing), the favicon/page-title background fetches (they build
//! `gpui::Image`s), and the inspector JS asset.

mod actions;
pub mod address;
pub mod browser_state;
pub mod host;
mod view;

pub use actions::{
    BROWSER_ADDRESS_KEY_CONTEXT, BROWSER_KEY_CONTEXT, BrowserAction, browser_keymap,
};
pub use address::*;
pub use browser_state::*;
pub use host::*;
pub use view::{BrowserView, ScriptOutcome, empty_state, should_show_native};
