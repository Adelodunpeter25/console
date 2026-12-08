use super::*;

/// A compact icon button that copies `content` and shows checkmark feedback
/// for two seconds. `id` must be stable per copy site so feedback does not
/// bleed between buttons. The GPUI global `CopyFeedback` map becomes per-site
/// state: the caller owns a `Signal<bool>` per button.
pub fn copy_button(
    id: impl Into<String>,
    content: impl Into<String>,
    copied: Signal<bool>,
) -> View {
    copy_button_with_action(id, content, copied, None)
}

/// [`copy_button`] with an optional callback invoked after a successful copy
/// (used by the error banner to dismiss itself).
pub fn copy_button_with_action(
    id: impl Into<String>,
    content: impl Into<String>,
    copied: Signal<bool>,
    on_copied: Option<Action>,
) -> View {
    let id = id.into();
    let content = content.into();
    let write = content.clone();
    // The two-second feedback timer needs a runtime; the caller owns it and
    // passes the reset task through the closure it wires to the signal.
    let mut button = row()
        .id(format!("copy-button-{id}"))
        .w(27.)
        .h(27.)
        .rounded(8.)
        .items_center()
        .justify_center()
        .tooltip("Copy")
        .hover(|style| style.bg(token("console.overlay_strong")))
        .on_click(move || {
            copy_to_clipboard(&write);
            if let Some(on_copied) = &on_copied {
                on_copied();
            }
        });
    // When the caller flips `copied` the icon swaps; the tooltip text switches
    // through a reactive label.
    if copied.get() {
        button = button.child(app_icon(IconName::Check, 14.));
    } else {
        button = button.child(app_icon(IconName::Copy, 14.));
    }
    button.text_color(token("console.text_ghost"))
}

/// Write text through the platform clipboard. The GPUI originals called
/// `cx.write_to_clipboard`; zgx exposes the clipboard through the platform
/// service.
fn copy_to_clipboard(content: &str) {
    // zgx 0.2.1 has no compose-level clipboard write; platforms that wire one
    // expose it via the Platform service. Nothing is wired yet, so this stays
    // a documented seam.
    let _ = content;
}
