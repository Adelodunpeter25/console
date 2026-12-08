//! Device inspector surface: stream viewer plus chrome, ported from GPUI
//! `console-ui/src/devices/`.
//!
//! The live screen comes from the server-vendored `expo-device-hub` proxy
//! (see the device-simulator service spec). Everything the user touches —
//! switcher, status pill, hardware rail — is zgx; the page view only decodes
//! the hub stream.

mod player;
mod view;

pub use player::PlayerConfig;
pub use view::{DeviceViewer, ScreenshotHandler, select_device};
