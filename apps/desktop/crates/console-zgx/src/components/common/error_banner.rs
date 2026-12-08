use super::*;

/// An optional labeled action rendered after the copy button (e.g. Retry on a
/// failed worktree launch).
pub struct BannerAction {
    pub label: String,
    pub on_click: Action,
}

/// The error banner: a rounded danger-tinted card. The GPUI version rendered
/// selectable markdown text; here the message is plain selectable text, and
/// the caller's selection plumbing is not carried over.
pub fn error_banner(
    message: impl Into<String>,
    on_copied: Option<Action>,
    copied: Signal<bool>,
    actions: Vec<BannerAction>,
) -> View {
    let message = message.into();
    let card = row()
        .w_full()
        .max_w(768.)
        .px(10.)
        .py(7.)
        .rounded(6.)
        .bg(token("console.surface"))
        .border(1.)
        .border_color(tinted(danger(), 0.35))
        .items_center()
        .gap(6.)
        .child(
            text(message.clone())
                .grow()
                .min_w(0.)
                .text_size(11.5)
                .text_color(danger())
                .selectable(true),
        )
        .child(copy_button_with_action(
            "error-copy",
            message,
            copied,
            on_copied,
        ));
    let mut card = card;
    for action in actions {
        card = card.child(action_button(action));
    }
    centered_stripe(card, 6.)
}

/// The banner's labeled action, styled like a compact text button.
fn action_button(action: BannerAction) -> View {
    let BannerAction { label, on_click } = action;
    row()
        .id(format!("error-banner-{label}"))
        .px(6.)
        .py(2.)
        .rounded(4.)
        .text_size(11.)
        .text_color(token("console.text"))
        .bg(tinted(danger(), 0.16))
        .hover(|style| style.bg(tinted(danger(), 0.32)))
        .on_click(move || on_click())
        .child(text(label))
}
