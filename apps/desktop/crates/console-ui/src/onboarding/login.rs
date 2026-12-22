//! The first screen: sign in to a Console account, or create one. A signed-in
//! account brings its servers with it, so there is no host or pairing code to
//! type.

use crate::input::ComposerInput;
use crate::primitives::icons::{IconName, app_icon};
use crate::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::rc::Rc;

#[derive(IntoElement)]
pub struct LoginScreen {
    pub creating: bool,
    pub name_input: Entity<ComposerInput>,
    pub email_input: Entity<ComposerInput>,
    pub password_input: Entity<ComposerInput>,
    /// Whether the password is showing as text.
    pub password_visible: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub on_submit: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_toggle_mode: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_toggle_password: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

fn field(
    theme: &Theme,
    label: &'static str,
    input: Entity<ComposerInput>,
    trailing: Option<gpui::AnyElement>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_secondary)
                .child(label),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(9.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(theme.border_strong)
                .bg(theme.canvas)
                .child(div().flex_1().min_w(px(0.0)).child(input))
                .children(trailing),
        )
}

impl RenderOnce for LoginScreen {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let ready = !self.busy;
        let on_submit = self.on_submit.clone();
        let on_toggle_mode = self.on_toggle_mode.clone();
        let on_toggle_password = self.on_toggle_password.clone();

        let eye = {
            let visible = self.password_visible;
            div()
                .id("login-password-eye")
                .flex_shrink_0()
                .size(px(26.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(|s| s.bg(theme.overlay))
                .on_mouse_down(MouseButton::Left, move |_e, w, cx| {
                    cx.stop_propagation();
                    on_toggle_password(w, cx);
                })
                .child(app_icon(
                    if visible {
                        IconName::EyeOff
                    } else {
                        IconName::Eye
                    },
                    16.0,
                    theme.text_secondary,
                ))
                .into_any_element()
        };

        div()
            .size_full()
            .bg(theme.canvas)
            .flex()
            .flex_col()
            .child(
                div()
                    .id("login-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(
                        div()
                            .w(px(380.0))
                            .px(px(8.0))
                            .py(px(40.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .text_size(px(30.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text)
                                    .child("Console"),
                            )
                            .child(
                                div()
                                    .mb(px(10.0))
                                    .text_size(px(14.0))
                                    .text_color(theme.text_secondary)
                                    .child(if self.creating {
                                        "Create your account"
                                    } else {
                                        "Sign in to see your servers"
                                    }),
                            )
                            .when(self.creating, |el| {
                                el.child(field(&theme, "Name", self.name_input.clone(), None))
                            })
                            .child(field(&theme, "Email", self.email_input.clone(), None))
                            .child(field(
                                &theme,
                                "Password",
                                self.password_input.clone(),
                                Some(eye),
                            ))
                            .when_some(self.error.clone(), |el, error| {
                                el.child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(theme.danger)
                                        .child(error),
                                )
                            })
                            .child(
                                div()
                                    .id("login-submit")
                                    .mt(px(6.0))
                                    .py(px(11.0))
                                    .flex()
                                    .justify_center()
                                    .rounded(px(8.0))
                                    .bg(theme.accent)
                                    .when(ready, |el| el.cursor_pointer().hover(|s| s.opacity(0.9)))
                                    .when(!ready, |el| el.opacity(0.6))
                                    .on_mouse_down(MouseButton::Left, move |_e, w, cx| {
                                        cx.stop_propagation();
                                        if ready {
                                            on_submit(w, cx);
                                        }
                                    })
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.on_inverse)
                                            .child(if self.busy {
                                                "Please wait…"
                                            } else if self.creating {
                                                "Create account"
                                            } else {
                                                "Sign in"
                                            }),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .id(ElementId::from("login-toggle-mode"))
                    .py(px(18.0))
                    .flex()
                    .justify_center()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_e, w, cx| {
                        cx.stop_propagation();
                        on_toggle_mode(w, cx);
                    })
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_secondary)
                            .child(if self.creating {
                                "Already have an account?"
                            } else {
                                "Don't have an account?"
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child(if self.creating { "Sign in" } else { "Sign up" }),
                    ),
            )
    }
}
