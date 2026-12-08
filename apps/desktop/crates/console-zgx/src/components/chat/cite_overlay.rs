//! Ported from GPUI `console-ui/src/chat/cite_overlay.rs`.
//!
//! The GPUI component paints an anchored overlay listing the sources behind a
//! citation marker in assistant markdown. Compose has no anchored overlay layer
//! for it yet, so nothing is ported here; cited links render through the
//! markdown renderer's own link handling instead.
