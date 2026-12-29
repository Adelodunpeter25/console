//! Native file picker, delegated to GPUI's platform prompt.
//!
//! LOCAL FILES (images and generic uploads). A folder chooser deliberately does not live here: the New
//! Project dialog needs a path on the *server's* filesystem, and a macOS
//! panel browses the Mac — useless whenever the backend is a remote host. That
//! flow uses an in-app browser over `/api/fs/browse` instead (see
//! `new_project_dialog.rs`). Images are the opposite case: an attachment is
//! read locally and uploaded, so the local panel is exactly right.
//!
//! `App::prompt_for_paths` drives `NSOpenPanel` through
//! `beginWithCompletionHandler:` — the ASYNCHRONOUS AppKit API. That detail is
//! the whole reason this file does not shell out or use `rfd`.
//!
//! DO NOT "simplify" this back to a blocking `rfd::FileDialog::pick_file`.
//! Those call `runModal`, which spins a nested AppKit run loop on the main
//! thread. That loop drains the main dispatch queue, which re-enters GPUI and
//! polls its own queued tasks — including `BlinkCursor::blink`, which calls
//! `AppCell::borrow_mut`. If the caller is inside `entity.update(...)` (which
//! holds that same `RefCell` borrow for its whole body), the re-entrant borrow
//! panics. Under the release profile's `panic = "abort"` that surfaces as
//! `EXC_BAD_ACCESS`, not a readable panic. It only reproduces when a blink
//! task happens to be pending, so it looks intermittent.
//!
//! `cx.defer` does NOT fix that: deferred callbacks are applied inside
//! `flush_effects`, which runs from inside `ApplicationHandle::update`, i.e.
//! still under the held borrow.
//!
//! So the API is deliberately SPLIT, and the split is the fix:
//!   - [`pick_files`] is SYNCHRONOUS. It only asks AppKit to show the
//!     panel and returns a receiver, so calling it inside an `entity.update`
//!     is cheap and holds no borrow across any modal loop.
//!   - [`resolve_paths`] is the async half. Awaiting it yields, and the
//!     dispatcher polls it later when no borrow is held.
//!
//! Callers must await the second half OFF the UI's current stack.

use std::path::PathBuf;

use anyhow::Result as AnyResult;
use futures::channel::oneshot;
use gpui::{App, PathPromptOptions};

/// The platform's reply: the chosen paths, or `None` for cancel.
///
/// The inner error is gpui's `anyhow::Result` (the panel failing to open — a
/// Linux possibility). Awaiting the receiver yields a second layer,
/// `oneshot::Canceled`, for the sender going away. A user pressing Cancel
/// arrives as `Ok(None)`.
pub type PathReply = oneshot::Receiver<AnyResult<Option<Vec<PathBuf>>>>;

/// Open the native file picker (any file, multiple selection). Returns once
/// the panel is *shown* — not once it is dismissed. Await the result with
/// [`resolve_paths`].
pub fn pick_files(cx: &mut App) -> PathReply {
    cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some("Select files".into()),
    })
}

/// The async half for [`pick_files`]: every chosen path, or an empty vec on
/// cancel / panel error.
pub async fn resolve_paths(receiver: PathReply) -> Vec<std::path::PathBuf> {
    let Ok(result) = receiver.await else {
        return Vec::new();
    };
    match result {
        Ok(paths) => paths.into_iter().flatten().collect(),
        Err(error) => {
            log::warn!("native path prompt failed: {error}");
            Vec::new()
        }
    }
}
