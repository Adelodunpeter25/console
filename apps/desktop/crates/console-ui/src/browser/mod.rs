//! Embedded native browser surface for Console desktop.
//!
//! Provides a complete native browser tab with navigation toolbar,
//! omnibox address resolution, focus management, geometry synchronization,
//! and overlay snapshot protection.

mod actions;
pub mod address;
pub mod agent_script;
pub mod browser_state;
mod route;
#[cfg(target_os = "macos")]
pub use browser_state::cookies;
pub mod host;
pub mod inspector;
#[cfg(target_os = "macos")]
pub(crate) mod native_utils;
mod view;

pub use actions::{
    BROWSER_ADDRESS_KEY_CONTEXT, BROWSER_KEY_CONTEXT, BrowserAddressCancel, BrowserBack,
    BrowserDevtools, BrowserForward, BrowserHardReload, BrowserReload, BrowserStop,
    FocusBrowserAddress, WebviewCopy, WebviewCut, WebviewPaste, WebviewSelectAll,
    init_browser_keybindings,
};
pub use address::*;
pub use host::*;
pub use inspector::*;
pub use route::*;
pub use view::{BrowserView, ScriptOutcome, should_show_native};
