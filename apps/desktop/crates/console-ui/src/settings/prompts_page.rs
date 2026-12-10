//! Saved prompts list: title-only chips come from these rows, so the
//! settings view keeps names, stored text, and their scope visible.

use std::rc::Rc;

use console_core::{ProjectInfo, Prompt};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::primitives::icons::{IconName, app_icon};
use crate::primitives::motion;
use crate::theme::Theme;

type PromptHandler = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
type ToggleHandler = Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct PromptsPage {
    pub prompts: Rc<[Prompt]>,
    pub projects: Rc<[ProjectInfo]>,
    pub loading: bool,
    pub on_open_add: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_open_edit: PromptHandler,
    pub on_toggle: ToggleHandler,
    pub on_delete: PromptHandler,
}

impl RenderOnce for PromptsPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let on_add = self.on_open_add.clone();
        let visible_prompts = self
            .prompts
            .iter()
            .filter(|prompt| {
                prompt.project_id.is_empty()
                    || self.projects.iter().any(|project| {
                        project.id == prompt.project_id
                            && (!project.name.is_empty() || !project.path.is_empty())
                    })
            })
            .collect::<Vec<_>>();

        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.text)
                                    .child("Prompts"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(theme.text_secondary)
                                    .child("Reusable prompts for agents. Enabled prompts show as chips in chat."),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-add-prompt")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(theme.accent)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.9))
                            .active(|s| s.opacity(0.75))
                            .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                cx.stop_propagation();
                                (on_add)(window, cx);
                            })
                            .child(app_icon(IconName::Plus, 13.0, theme.on_inverse))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme.on_inverse)
                                    .child("Add prompt"),
                            ),
                    ),
            )
            .when(self.loading, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .py(px(48.0))
                        .gap(px(8.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(theme.border)
                        .child(motion::spin(IconName::LoadingDot, 14.0, theme.accent))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_secondary)
                                .child("Loading prompts…"),
                        ),
                )
            })
            .when(!self.loading && visible_prompts.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .py(px(48.0))
                        .gap(px(8.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme.text)
                                .child("No prompts saved"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_secondary)
                                .child("Add a named prompt to reuse its instructions from the composer."),
                        ),
                )
            })
            .when(!self.loading && !visible_prompts.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .gap(px(8.0))
                        .children(visible_prompts.iter().map(|prompt| {
                            let id = prompt.id.clone();
                            let scope = if prompt.project_id.is_empty() {
                                "Global".to_string()
                            } else {
                                self.projects
                                    .iter()
                                    .find(|p| p.id == prompt.project_id)
                                    .map(|p| {
                                        if p.name.is_empty() {
                                            p.path.clone()
                                        } else {
                                            p.name.clone()
                                        }
                                    })
                                    .unwrap_or_default()
                            };
                            let on_edit = self.on_open_edit.clone();
                            let on_toggle = self.on_toggle.clone();
                            let on_delete = self.on_delete.clone();
                            let edit_id = id.clone();
                            let toggle_id = id.clone();
                            let delete_id = id.clone();

                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .min_w_0()
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(theme.border)
                                .bg(if prompt.enabled {
                                    theme.surface
                                } else {
                                    theme.inset
                                })
                                .px(px(12.0))
                                .py(px(9.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(theme.text)
                                                        .child(prompt.name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(1.0))
                                                        .rounded(px(999.0))
                                                        .border_1()
                                                        .border_color(theme.border)
                                                        .text_size(px(10.0))
                                                        .text_color(theme.text_secondary)
                                                        .child(scope),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_secondary)
                                                .truncate()
                                                .child(prompt.content.clone()),
                                        ),
                                )
                                .child(toggle_button(
                                    format!("prompt-toggle-{id}"),
                                    prompt.enabled,
                                    theme.border,
                                    theme.accent,
                                    theme.overlay,
                                    theme.on_inverse,
                                    move |enabled, window, cx| {
                                        (on_toggle)(toggle_id.clone(), enabled, window, cx)
                                    },
                                ))
                                .child(
                                    div()
                                        .id(format!("prompt-edit-{id}"))
                                        .cursor_pointer()
                                        .p(px(4.0))
                                        .rounded(px(5.0))
                                        .hover(|s| s.bg(theme.overlay))
                                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                            cx.stop_propagation();
                                            (on_edit)(edit_id.clone(), window, cx);
                                        })
                                        .child(app_icon(IconName::Pencil, 13.0, theme.text_secondary)),
                                )
                                .child(
                                    div()
                                        .id(format!("prompt-delete-{id}"))
                                        .cursor_pointer()
                                        .p(px(4.0))
                                        .rounded(px(5.0))
                                        .hover(|s| s.bg(theme.danger.opacity(0.12)))
                                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                            cx.stop_propagation();
                                            (on_delete)(delete_id.clone(), window, cx);
                                        })
                                        .child(app_icon(IconName::TrashBinMinimalistic, 13.0, theme.danger)),
                                )
                        })),
                )
            })
    }
}

fn toggle_button<F>(
    id: impl Into<gpui::ElementId>,
    enabled: bool,
    border: gpui::Hsla,
    accent: gpui::Hsla,
    overlay: gpui::Hsla,
    on_inverse: gpui::Hsla,
    on_click: F,
) -> gpui::AnyElement
where
    F: Fn(bool, &mut Window, &mut App) + 'static,
{
    div()
        .id(id)
        .w(px(28.0))
        .h(px(16.0))
        .rounded(px(999.0))
        .border_1()
        .border_color(if enabled { accent } else { border })
        .bg(if enabled {
            accent
        } else {
            overlay
        })
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_click(!enabled, window, cx);
        })
        .child(
            div()
                .ml(if enabled { px(15.0) } else { px(3.0) })
                .mt(px(2.0))
                .w(px(10.0))
                .h(px(10.0))
                .rounded(px(999.0))
                .bg(if enabled { on_inverse } else { border }),
        )
        .into_any_element()
}
