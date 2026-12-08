//! Ported from GPUI `console-ui/src/chat/image.rs`.
//!
//! The GPUI component decodes and caches image payloads (`gpui::Image` from
//! base64), keeps per-session and per-workspace image clients, and owns the
//! preview handler the transcript calls when a thumbnail is clicked.
//!
//! Compose cannot decode those payloads in this crate yet, so only the handler
//! type survives the port; the bubbles render a placeholder tile in place of a
//! decoded preview (see `message_bubble.rs`).

use std::rc::Rc;

/// Opens a workspace image preview. The payload is the attachment's raw
/// base64 string, since no decoded image type exists here yet.
pub type PreviewImageHandler = Rc<dyn Fn(String)>;
