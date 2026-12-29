//! Saved prompts list: title-only chips come from these rows, so the
//! settings view keeps names, stored text, and their scope visible.

use super::kit::{
    card, empty, icon_action, icon_button_labelled, note, page, row, section, toggle_switch,
};
use crate::primitives::icons::IconName;
use crate::primitives::motion;
use crate::theme::Theme;
use console_core::{ProjectInfo, Prompt};
use gpui::prelude::FluentBuilder;
use gpui::{App, ElementId, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px};
use std::rc::Rc;

type PromptHandler = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
type ToggleHandler = Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct PromptsPage {
    pub prompts: Rc<[Prompt]>,
    pub projects: Rc<[ProjectInfo]>,
    pub loading: bool,
    /// Id of the one prompt whose toggle is still running, if any.
    pub pending: Option<String>,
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

        let add = icon_button_labelled(
            &theme,
            "btn-add-prompt",
            IconName::Plus,
            "Add prompt",
            true,
            move |window, cx| (on_add)(window, cx),
        );

        // Global prompts first, then one card per project.
        let mut scopes: Vec<(String, Vec<&Prompt>)> = Vec::new();
        for prompt in visible_prompts.iter().copied() {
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
            match scopes.iter_mut().find(|(name, _)| name == &scope) {
                Some((_, list)) => list.push(prompt),
                None => scopes.push((scope, vec![prompt])),
            }
        }
        scopes.sort_by_key(|(name, _)| name != "Global");

        page(
            &theme,
            "Prompts",
            "Reusable instructions. Enabled prompts show as chips in chat.",
            Some(add.into_any_element()),
        )
        .when(self.loading, |el| {
            el.child(
                card(&theme)
                    .items_center()
                    .gap(px(8.0))
                    .py(px(48.0))
                    .child(motion::spin(IconName::LoadingDot, 14.0, theme.accent))
                    .child(note(&theme, "Loading prompts…")),
            )
        })
        .when(!self.loading && scopes.is_empty(), |el| {
            el.child(empty(
                &theme,
                IconName::Compose,
                "No prompts saved. Add one to reuse its instructions from the composer.",
            ))
        })
        .when(!self.loading, |el| {
            el.children(scopes.into_iter().map(|(scope, prompts)| {
                let rows = prompts.into_iter().enumerate().map(|(index, prompt)| {
                    let id = prompt.id.clone();
                    let enabled = prompt.enabled;
                    let on_edit = self.on_open_edit.clone();
                    let on_toggle = self.on_toggle.clone();
                    let on_delete = self.on_delete.clone();
                    let edit_id = id.clone();
                    let toggle_id = id.clone();
                    let delete_id = id.clone();
                    let is_pending = self.pending.as_deref() == Some(prompt.id.as_str());

                    row(&theme, index)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .when(is_pending, |el| el.opacity(0.6))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(prompt.name.clone()),
                                )
                                .child(note(&theme, prompt.content.clone()).truncate()),
                        )
                        .child(toggle_switch(
                            &theme,
                            enabled,
                            is_pending,
                            ElementId::from(format!("prompt-toggle-{id}")),
                            move |window, cx| (on_toggle)(toggle_id.clone(), !enabled, window, cx),
                        ))
                        .child(icon_action(
                            &theme,
                            ElementId::from(format!("prompt-edit-{id}")),
                            IconName::Pencil,
                            theme.text_secondary,
                            move |window, cx| (on_edit)(edit_id.clone(), window, cx),
                        ))
                        .child(icon_action(
                            &theme,
                            ElementId::from(format!("prompt-delete-{id}")),
                            IconName::TrashBinMinimalistic,
                            theme.danger,
                            move |window, cx| (on_delete)(delete_id.clone(), window, cx),
                        ))
                });
                section(
                    &theme,
                    scope,
                    None::<gpui::Div>,
                    card(&theme).children(rows),
                )
            }))
        })
    }
}
