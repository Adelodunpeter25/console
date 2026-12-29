use super::kit::{card, error_note, note, page, row, section};
use crate::common::{ModelRolePicker, PickerTab};
use crate::input::ComposerInput;
use console_core::{Model, ProviderCatalogEntry, SelectedModel};
use gpui::prelude::FluentBuilder;
use gpui::{App, Entity, IntoElement, ParentElement, RenderOnce, Window};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(IntoElement)]
pub struct ModelsPage {
    pub providers: Rc<[ProviderCatalogEntry]>,
    pub models_by_provider: Rc<HashMap<String, Vec<Model>>>,
    pub tabs: [PickerTab; 2],
    pub favorites: Rc<HashSet<String>>,
    pub vision_input: Entity<ComposerInput>,
    pub smol_input: Entity<ComposerInput>,
    pub menus: [crate::primitives::ContextMenuHandle; 2],
    pub searches: [Entity<ComposerInput>; 2],
    pub on_select:
        Rc<dyn Fn(String, String, String, Entity<ComposerInput>, &mut Window, &mut App) + 'static>,
    pub on_clear: Rc<dyn Fn(Entity<ComposerInput>, &mut Window, &mut App) + 'static>,
    pub on_tab: Rc<dyn Fn(usize, PickerTab, &mut Window, &mut App) + 'static>,
    pub on_favorite: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    pub saving: bool,
    pub error: Option<String>,
}

impl RenderOnce for ModelsPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = crate::theme::Theme::current(cx);
        let picker = |idx: usize,
                      label: &'static str,
                      description: &'static str,
                      input: Entity<ComposerInput>,
                      menu: crate::primitives::ContextMenuHandle,
                      search: Entity<ComposerInput>| {
            let value = input.read(cx).content().trim().to_string();
            let selected = value
                .split_once('/')
                .map(|(provider, model_id)| SelectedModel {
                    provider: provider.to_string(),
                    model_id: model_id.to_string(),
                });
            let callback = self.on_select.clone();
            let tab_cb = self.on_tab.clone();
            let clear_cb = self.on_clear.clone();
            let search_query = search.read(cx).content().to_string();
            let input_clone = input.clone();
            ModelRolePicker {
                label,
                description,
                selected,
                providers: self.providers.clone(),
                models_by_provider: self.models_by_provider.clone(),
                active_tab: self.tabs[idx].clone(),
                favorites: self.favorites.clone(),
                menu,
                search,
                search_query,
                on_select: Rc::new(move |provider, model, window, cx| {
                    callback(
                        label.to_lowercase(),
                        provider,
                        model,
                        input.clone(),
                        window,
                        cx,
                    )
                }),
                on_clear: Some(Rc::new(move |window, cx| {
                    clear_cb(input_clone.clone(), window, cx);
                })),
                on_tab: Rc::new(move |tab, window, cx| {
                    tab_cb(idx, tab, window, cx);
                }),
                on_favorite: self.on_favorite.clone(),
            }
        };
        let [vision_menu, smol_menu] = self.menus.clone();
        let [vision_search, smol_search] = self.searches.clone();
        let vision = picker(
            0,
            "Vision",
            "Reads images and screenshots",
            self.vision_input.clone(),
            vision_menu,
            vision_search,
        );
        let smol = picker(
            1,
            "Smol",
            "Titles, summaries and suggestions. Suggestions stay off until set.",
            self.smol_input.clone(),
            smol_menu,
            smol_search,
        );
        let rows = card(&theme)
            .child(row(&theme, 0).child(vision))
            .child(row(&theme, 1).child(smol));

        page(
            &theme,
            "Models",
            "Pick a model for each background role. Unset roles use the chat model. Changes save as you choose.",
            None,
        )
        .child(section(&theme, "Model roles", None::<gpui::Div>, rows))
        .when(self.saving, |el| el.child(note(&theme, "Saving…")))
        .when_some(self.error.clone(), |el, error| {
            el.child(error_note(&theme, error))
        })
    }
}
