use super::*;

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
                .child(div().w(user_width).h(38.).rounded(14.).bg(user_color)),
        )
        .child(
            column().w_full().gap(10.).children(
                assistant_widths
                    .iter()
                    .map(|&w| div().w_percent(w * 100.).h(14.).rounded(6.).bg(assistant_color)),
            ),
        )
}

/// The pulse skeleton shown while a session's first reply loads.
pub fn chat_loading_skeleton() -> View {
    let user_color = rgba(0x2A2A2E99);
    let assistant_color = rgba(0x20202499);
    row()
        .w_full()
        .grow()
        .min_h(0.)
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
