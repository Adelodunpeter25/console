//! The building blocks every settings page is made of: a page header, titled
//! cards of rows, and the few controls that sit in them.

use crate::primitives::icons::{IconName, app_icon};
use crate::primitives::motion;
use crate::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Div, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled, Window,
    div, px,
};
/// A page's column, starting with its title, one line about it and its main action.
pub fn page(
    theme: &Theme,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    action: Option<AnyElement>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(px(24.0))
        .child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .gap(px(24.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(22.0))
                                .line_height(px(30.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text)
                                .child(title.into()),
                        )
                        .child(note(theme, description)),
                )
                .children(action),
        )
}

pub fn note(theme: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.5))
        .text_color(theme.text_secondary)
        .child(text.into())
}

pub fn error_note(theme: &Theme, text: impl Into<SharedString>) -> Div {
    note(theme, text).text_color(theme.danger)
}

pub fn card(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .rounded(px(12.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.raised)
}

pub fn section(
    theme: &Theme,
    title: impl Into<SharedString>,
    action: Option<impl IntoElement>,
    body: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .min_h(px(24.0))
                .px(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text)
                        .child(title.into()),
                )
                .children(action),
        )
        .child(body)
}

/// One line of a card. Every row but the first is ruled off from the one above.
pub fn row(theme: &Theme, index: usize) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .min_h(px(58.0))
        .px(px(16.0))
        .py(px(10.0))
        .when(index > 0, |el| el.border_t_1().border_color(theme.border))
}

pub fn row_text(
    theme: &Theme,
    title: impl Into<SharedString>,
    line: impl Into<SharedString>,
    line_color: Hsla,
) -> Div {
    let line = line.into();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .truncate()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .child(title.into()),
        )
        .when(!line.is_empty(), |el| {
            el.child(div().text_size(px(12.0)).text_color(line_color).child(line))
        })
}

fn base_button(theme: &Theme, id: impl Into<ElementId>, primary: bool) -> Stateful<Div> {
    let hover = theme.overlay_strong;
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .h(px(30.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(if primary {
            theme.accent
        } else {
            theme.border_strong
        })
        .bg(if primary { theme.accent } else { theme.overlay })
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if primary {
            theme.on_inverse
        } else {
            theme.text
        })
        .cursor_pointer()
        .when(primary, |el| el.hover(|s| s.opacity(0.9)))
        .when(!primary, |el| el.hover(move |s| s.bg(hover)))
}

pub fn button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    primary: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    base_button(theme, id, primary)
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(label.into())
}

pub fn icon_button_labelled(
    theme: &Theme,
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    primary: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let color = if primary {
        theme.on_inverse
    } else {
        theme.text_secondary
    };
    base_button(theme, id, primary)
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(app_icon(icon, 13.0, color))
        .child(label.into())
}

pub fn danger_button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    button(theme, id, label, false, on_click).text_color(theme.danger)
}

fn text_button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    hover: Hsla,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(2.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.text_secondary)
        .cursor_pointer()
        .hover(move |s| s.text_color(hover))
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(label.into())
}

/// A text-only button, so actions stay quieter than the rows they act on.
pub fn quiet_button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    text_button(theme, id, label, theme.text, on_click)
}

pub fn remove_button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    text_button(theme, id, label, theme.danger, on_click).text_color(theme.danger)
}

pub fn icon_action(
    theme: &Theme,
    id: impl Into<ElementId>,
    icon: IconName,
    color: Hsla,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let hover = theme.overlay_strong;
    div()
        .id(id)
        .flex_none()
        .p(px(5.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(app_icon(icon, 14.0, color))
}

pub fn led(color: Hsla) -> Div {
    div().flex_none().size(px(8.0)).rounded_full().bg(color)
}

pub fn tag(theme: &Theme, label: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .flex_none()
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(5.0))
        .bg(theme.overlay_strong)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(label.into())
}

pub fn switch(theme: &Theme, on: bool) -> Div {
    div()
        .flex_none()
        .w(px(32.0))
        .h(px(18.0))
        .p(px(2.0))
        .rounded_full()
        .flex()
        .when(on, |el| el.justify_end().bg(theme.success))
        .when(!on, |el| el.bg(theme.border_strong))
        .child(div().size(px(14.0)).rounded_full().bg(theme.text))
}

/// A switch row: the label dims while its own change is running and its
/// switch is replaced by a spinner, while every other row stays live.
pub fn toggle_switch(
    theme: &Theme,
    on: bool,
    pending: bool,
    id: impl Into<ElementId>,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    // The fixed width reserves the spinner space, so the row does not jump when it appears.
    div()
        .flex_none()
        .w(px(54.0))
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .when(pending, |el| {
            el.child(motion::spin(
                IconName::LoaderCircle,
                14.0,
                theme.text_secondary,
            ))
        })
        .child(
            switch(theme, on)
                .id(id)
                .when(!pending, |el| {
                    el.cursor_pointer()
                        .on_click(move |_, window, cx| on_toggle(window, cx))
                })
                .when(pending, |el| el.opacity(0.5)),
        )
}

pub fn input_box(theme: &Theme, input: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_h(px(34.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.inset)
        .child(input)
}

pub fn empty(theme: &Theme, icon: IconName, text: impl Into<SharedString>) -> Div {
    card(theme)
        .items_center()
        .gap(px(8.0))
        .p(px(32.0))
        .child(app_icon(icon, 24.0, theme.text_ghost))
        .child(note(theme, text))
}
