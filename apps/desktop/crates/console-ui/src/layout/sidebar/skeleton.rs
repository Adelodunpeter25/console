//! Placeholder shaped like the real sidebar list, shown until the first
//! server has answered. Mirrors the project-group anatomy (label, group
//! headers, session rows) so real rows land without layout jump, and rides
//! the shared pulse clock like the chat and pull-request skeletons.

use std::time::Duration;

use gpui::{
    AnyElement, Hsla, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px, relative,
};

use crate::primitives::motion;
use crate::theme::Theme;

use super::item_row::{ROW_GAP, STATUS_SLOT};

const PULSE_PERIOD: Duration = Duration::from_millis(1400);

fn bar(width: gpui::Length, height: f32, radius: f32, color: Hsla) -> AnyElement {
    div()
        .w(width)
        .h(px(height))
        .rounded(px(radius))
        .bg(color)
        .into_any_element()
}

/// A "My workspaces" label: a short bar at label height.
fn skeleton_workspaces_label(color: Hsla) -> AnyElement {
    div()
        .w_full()
        .h(px(28.0))
        .mt(px(6.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .child(bar(px(76.0).into(), 12.0, 5.0, color))
        .into_any_element()
}

/// A collapsible project header: chevron square, title bar, count bar.
fn skeleton_project_header(color: Hsla, title_width: f32) -> AnyElement {
    div()
        .w_full()
        .h(px(32.0))
        .mt(px(4.0))
        .px(px(8.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(bar(px(12.0).into(), 12.0, 4.0, color))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(bar(px(title_width).into(), 14.0, 5.0, color))
                .child(bar(px(16.0).into(), 11.0, 4.0, color)),
        )
        .into_any_element()
}

/// One session row: status dot, a title bar of varying width, and on some
/// rows a short second line where host/branch text would sit.
fn skeleton_session_row(color: Hsla, title_fraction: f32, second_line: bool) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .min_h(px(36.0))
        .py(px(6.0))
        .px(px(6.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .gap_x(px(ROW_GAP))
        .mb(px(2.0))
        .child(
            div()
                .size(px(STATUS_SLOT))
                .flex_none()
                .rounded(px(10.0))
                .bg(color),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_y(px(4.0))
                .child(bar(relative(title_fraction).into(), 12.0, 5.0, color))
                .when(second_line, |col| {
                    col.child(bar(relative(0.28).into(), 10.0, 4.0, color))
                }),
        )
        .into_any_element()
}

fn skeleton_project_group(
    color: Hsla,
    header_width: f32,
    titles: &[f32],
    offset: usize,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(skeleton_project_header(color, header_width))
        .child(
            div()
                .w_full()
                .pl(px(6.0))
                .flex()
                .flex_col()
                .children(titles.iter().enumerate().map(|(i, fraction)| {
                    skeleton_session_row(color, *fraction, (offset + i) % 3 == 1)
                })),
        )
        .into_any_element()
}

pub fn sidebar_loading_skeleton(theme: Theme) -> AnyElement {
    motion::pulse(PULSE_PERIOD, move |phase| {
        let wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
        let alpha = 0.45 + 0.35 * wave;
        let color = theme.raised.opacity(alpha);

        div()
            .w_full()
            .flex()
            .flex_col()
            .child(skeleton_workspaces_label(color))
            .child(skeleton_project_group(
                color,
                104.0,
                &[0.42, 0.58, 0.34, 0.5],
                0,
            ))
            .child(skeleton_project_group(color, 88.0, &[0.52, 0.38, 0.62], 4))
            .into_any_element()
    })
    .every(2)
    .into_any_element()
}
