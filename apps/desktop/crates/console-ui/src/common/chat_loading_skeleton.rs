use std::time::Duration;

use gpui::{AnyElement, Hsla, IntoElement, div, prelude::*, px, relative};

use crate::primitives::motion;
use crate::theme::Theme;

const PULSE_PERIOD: Duration = Duration::from_millis(1400);

fn skeleton_bar(width: gpui::Length, height: f32, radius: f32, color: Hsla) -> AnyElement {
    div()
        .w(width)
        .h(px(height))
        .rounded(px(radius))
        .bg(color)
        .into_any_element()
}

fn skeleton_turn(
    user_width: f32,
    assistant_widths: &[f32],
    user_color: Hsla,
    assistant_color: Hsla,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .w_full()
                .flex()
                .justify_end()
                .child(skeleton_bar(px(user_width).into(), 38.0, 14.0, user_color)),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .children(
                    assistant_widths
                        .iter()
                        .map(|&w| skeleton_bar(relative(w).into(), 14.0, 6.0, assistant_color)),
                ),
        )
        .into_any_element()
}

pub fn chat_loading_skeleton(theme: Theme) -> impl IntoElement {
    motion::pulse(PULSE_PERIOD, move |phase| {
        let wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
        let alpha = 0.45 + 0.35 * wave;
        let user_color = theme.raised.opacity(alpha);
        let assistant_color = theme.surface.opacity(alpha);

        div()
            .size_full()
            .px(px(20.0))
            .py(px(24.0))
            .flex()
            .justify_center()
            .overflow_hidden()
            .child(
                div()
                    .w_full()
                    .max_w(px(768.0))
                    .flex()
                    .flex_col()
                    .gap(px(28.0))
                    .child(skeleton_turn(
                        220.0,
                        &[0.88, 0.72, 0.54],
                        user_color,
                        assistant_color,
                    ))
                    .child(skeleton_turn(
                        300.0,
                        &[0.94, 0.82, 0.66, 0.40],
                        user_color,
                        assistant_color,
                    )),
            )
            .into_any_element()
    })
    .every(2)
}
