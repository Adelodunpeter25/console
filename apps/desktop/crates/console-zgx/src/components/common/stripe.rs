use super::*;

/// The GPUI `centered_stripe`: the full-width strip that centers a card on the
/// 768px content column, so every banner and card aligns with the transcript.
pub fn centered_stripe(child: impl Into<View>, padding_y: f32) -> View {
    row()
        .w_full()
        .px(20.)
        .py(padding_y)
        .justify_center()
        .child(child.into())
}
