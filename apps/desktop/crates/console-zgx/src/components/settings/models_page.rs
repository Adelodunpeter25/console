//! The model-role page, as GPUI `models_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/models_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use crate::icons::{IconName, app_icon};
use console_core::{Model, ProviderCatalogEntry};
use std::collections::HashMap;
use std::rc::Rc;
use zgx::{compose::View, reactive::Signal};

/// Which group the role pickers browse, as the GPUI picker's tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerTab {
    Providers,
    Favorites,
}

pub struct ModelsPage {
    pub providers: Rc<[ProviderCatalogEntry]>,
    pub models_by_provider: Rc<HashMap<String, Vec<Model>>>,
    pub tabs: [PickerTab; 2],
    pub favorites: Rc<std::collections::HashSet<String>>,
    /// The `provider/model-id` text of each role, edited in place.
    pub vision_input: Signal<String>,
    pub smol_input: Signal<String>,
    pub vision_search: Signal<String>,
    pub smol_search: Signal<String>,
    pub on_select: Rc<dyn Fn(String, String, String)>,
    pub on_clear: Rc<dyn Fn(String)>,
    pub on_tab: Rc<dyn Fn(usize, PickerTab)>,
    pub on_favorite: Rc<dyn Fn(String, String)>,
    pub on_save: Rc<dyn Fn()>,
    pub saving: bool,
    pub error: Option<String>,
}

impl ModelsPage {
    pub fn view(&self) -> View {
        let mut card = column()
            .p(14.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .gap(14.)
            .child(self.role_picker(
                0,
                "Vision",
                "Image and screenshot inspection model",
                &self.vision_input,
                &self.vision_search,
            ))
            .child(self.role_picker(
                1,
                "Smol",
                "Fast model for titles, summaries and suggestions. Suggestions stay off until it is set.",
                &self.smol_input,
                &self.smol_search,
            ))
            .child(accent_button("Save model roles", { let f = self.on_save.clone(); move || f() }));
        if self.saving {
            card = card.child(
                text("Saving…")
                    .text_size(12.)
                    .text_color(t("console.text_secondary")),
            );
        }
        if let Some(error) = &self.error {
            card = card.child(
                text(error.clone())
                    .text_size(12.)
                    .text_wrap(true)
                    .text_color(danger()),
            );
        }

        column()
            .gap(16.)
            .child(page_header(
                "Model roles",
                "Choose the model used for each harness role. Roles left not set use the chat model.",
            ))
            .child(card)
    }

    /// One role: its current `provider/model` value, a search field, and the
    /// matching providers and models to pick from.
    fn role_picker(
        &self,
        index: usize,
        label: &'static str,
        description: &str,
        value: &Signal<String>,
        search: &Signal<String>,
    ) -> View {
        let selected = value.get();
        let trimmed = selected.trim().to_string();
        let query = search.get().to_lowercase();

        let mut picker = column()
            .gap(8.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(
                        column()
                            .gap(2.)
                            .child(
                                text(label)
                                    .text_size(13.)
                                    .font_weight(500)
                                    .text_color(t("console.text")),
                            )
                            .child(
                                text(description)
                                    .text_size(11.5)
                                    .text_wrap(true)
                                    .text_color(t("console.text_secondary")),
                            ),
                    )
                    .children((!trimmed.is_empty()).then(|| {
                        ghost_button("Clear", {
                            let on_clear = self.on_clear.clone();
                            let label = label.to_string();
                            move || on_clear(label.clone())
                        })
                    })),
            )
            .child(
                text_input(format!("{label} model search"), search.clone())
                    .w_full()
                    .px(8.)
                    .py(6.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(border_strong())
                    .bg(inset())
                    .text_size(12.)
                    .text_color(t("console.text")),
            )
            .child(
                text(if trimmed.is_empty() {
                    "Not set — uses the chat model.".to_string()
                } else {
                    format!("Selected: {trimmed}")
                })
                .text_size(11.5)
                .text_color(t("console.text_tertiary")),
            );

        // Providers whose catalog entry matches the search, with their
        // models; picking one fills the role's `provider/model` value.
        let favorites = self.favorites.clone();
        let matching: Vec<&ProviderCatalogEntry> = self
            .providers
            .iter()
            .filter(|provider| query.is_empty() || provider.name.to_lowercase().contains(&query))
            .collect();
        picker = picker.child(column().gap(6.).children(matching.iter().map(|provider| {
            let provider_id = provider.name.clone();
            let models = self
                .models_by_provider
                .get(&provider_id)
                .cloned()
                .unwrap_or_default();
            let models: Vec<Model> = models
                .into_iter()
                .filter(|model| {
                    let name = model_name(model).to_lowercase();
                    query.is_empty() || name.contains(&query)
                })
                .collect();
            let is_favorite = favorites.contains(&provider_id);

            column()
                .gap(4.)
                .child(
                    row()
                        .gap(6.)
                        .items_center()
                        .child(
                            text(provider.display_name.clone())
                                .text_size(12.)
                                .font_weight(500)
                                .text_color(t("console.text")),
                        )
                        .children(is_favorite.then(|| {
                            row()
                                .text_color(t("console.accent"))
                                .child(app_icon(IconName::StarFill, 11.))
                        })),
                )
                .child(
                    row()
                        .flex_wrap()
                        .gap(4.)
                        .children(models.into_iter().map(|model| {
                            let model_id = model_id_of(&model);
                            let is_selected = trimmed == format!("{provider_id}/{model_id}");
                            button()
                                .px(8.)
                                .py(3.)
                                .rounded(5.)
                                .bg(if is_selected {
                                    t("console.accent")
                                } else {
                                    t("console.overlay")
                                })
                                .cursor(Cursor::Pointer)
                                .hover(|s| s.bg(t("console.overlay_strong")))
                                .on_click({
                                    let on_select = self.on_select.clone();
                                    let provider_id = provider_id.clone();
                                    let model_id = model_id.clone();
                                    let label = label.to_string();
                                    move || {
                                        on_select(
                                            label.clone(),
                                            provider_id.clone(),
                                            model_id.clone(),
                                        )
                                    }
                                })
                                .child(text(model_id).text_size(11.5).text_color(if is_selected {
                                    on_inverse()
                                } else {
                                    t("console.text_secondary")
                                }))
                        })),
                )
        })));

        // The favorites/providers split the GPUI picker showed as tabs.
        picker.child(
            row()
                .gap(6.)
                .child(
                    button()
                        .px(8.)
                        .py(3.)
                        .rounded(5.)
                        .bg(if self.tabs[index] == PickerTab::Providers {
                            t("console.overlay_strong")
                        } else {
                            t("console.overlay")
                        })
                        .on_click({
                            let on_tab = self.on_tab.clone();
                            move || on_tab(index, PickerTab::Providers)
                        })
                        .child(
                            text("All providers")
                                .text_size(11.)
                                .text_color(t("console.text_secondary")),
                        ),
                )
                .child(
                    button()
                        .px(8.)
                        .py(3.)
                        .rounded(5.)
                        .bg(if self.tabs[index] == PickerTab::Favorites {
                            t("console.overlay_strong")
                        } else {
                            t("console.overlay")
                        })
                        .on_click({
                            let on_tab = self.on_tab.clone();
                            move || on_tab(index, PickerTab::Favorites)
                        })
                        .child(
                            text("Favorites")
                                .text_size(11.)
                                .text_color(t("console.text_secondary")),
                        ),
                ),
        )
    }
}

fn model_name(model: &Model) -> &str {
    // The wire type carries only an id; use it as the label.
    &model.id
}

fn model_id_of(model: &Model) -> String {
    model.id.clone()
}
