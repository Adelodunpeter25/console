use super::*;

fn skeleton_bar(width: f32, height: f32, radius: f32, color: Color) -> View {
    div().w(width).h(height).rounded(radius).bg(color)
}

fn skeleton_turn(
    user_width: f32,
    assistant_widths: &[f32],
    user_color: Color,
    assistant_color: Color,
) -> View {
    column()
        .w_full()
        .gap(16.)
        .child(
            row()
                .w_full()
                .justify_end()
                .child(skeleton_bar(user_width, 38., 14., user_color)),
        )
        .child(
            column().w_full().gap(10.).children(
                assistant_widths
                    .iter()
                    .map(|&w| skeleton_bar(w * 768., 14., 6., assistant_color)),
            ),
        )
}

/// The pulse skeleton shown while a session's first reply loads. The GPUI
/// version drove opacity from a motion pulse; here the wave phase is computed
/// once per paint via a reactive text, and the bars keep a fixed mid alpha.
pub fn chat_loading_skeleton() -> View {
    let user_color = rgba(0x8B8B909E);
    let assistant_color = rgba(0x6A6A709E);
    column()
        .w_full()
        .h_full()
        .px(20.)
        .py(24.)
        .justify_center()
        .overflow_hidden()
        .child(
            column()
                .w_full()
                .max_w(768.)
                .gap(28.)
                .child(skeleton_turn(
                    220.,
                    &[0.88, 0.72, 0.54],
                    user_color,
                    assistant_color,
                ))
                .child(skeleton_turn(
                    300.,
                    &[0.94, 0.82, 0.66, 0.40],
                    user_color,
                    assistant_color,
                )),
        )
}
