use super::*;

/// The agent notice banner: a neutral strip for transient status notices such
/// as a context-compaction summary.
pub fn notice_banner(message: impl Into<String>) -> View {
    centered_stripe(
        row()
            .w_full()
            .max_w(768.)
            .px(10.)
            .py(6.)
            .rounded(6.)
            .bg(token("console.overlay"))
            .text_size(11.5)
            .text_color(token("console.text_tertiary"))
            .child(text(message.into())),
        6.,
    )
}
