//! Ported from GPUI `console-ui/src/chat/diff_popover.rs`.
//!
//! The GPUI component wraps a changed-file chip in a hover popover that lazily
//! fetches and renders the file's diff. Compose has no anchored hover popover
//! yet, so nothing is ported here; [`super::change_chips`] opens the diff
//! directly through `OpenChangeHandler` instead.
