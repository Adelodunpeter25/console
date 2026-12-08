use super::*;

/// Which list the model picker's rail shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerTab {
    Favorites,
    Provider(String),
}

/// The provider brand mark id. The GPUI version returned a
/// `provider_svg_path` string; the zgx icon set maps providers through
/// `crate::icons::provider_app_icon`, so this returns the id to hand that
/// helper (empty means the generic sparkle).
pub fn provider_svg_path(provider: &str) -> String {
    let provider = provider.to_ascii_lowercase();
    match provider.as_str() {
        "google" | "antigravity" | "opencode" | "codex" | "openai" | "chatgpt" | "claude"
        | "anthropic" | "deepseek" | "grok" | "cursor" | "amp" | "pi" | "devin" => provider,
        _ => String::new(),
    }
}

/// `provider-3.5-sonnet` → `Provider 3.5 Sonnet`. console_shared's
/// `format::format_model_name` is not a dependency of this crate, so the same
/// rule lives here: split on separators, uppercase each part.
pub fn format_model_name(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for (index, part) in id.split(['-', '_', '.']).enumerate() {
        if index > 0 {
            out.push(' ');
        }
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        let first = chars.next().unwrap();
        out.extend(first.to_uppercase());
        out.push_str(chars.as_str());
    }
    out
}

/// `200000` → `"200k"`, `1000000` → `"1.0M"`. Local copy of
/// `console_shared::format::format_context_window`.
pub fn format_context_window(tokens: i64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{}k", tokens / 1_000)
    } else {
        format!("{tokens}")
    }
}

/// Visible row of the model picker: (provider id, provider display, model).
type ModelRow = (String, String, console_core::Model);

/// Resolve the tab's display rows: favorites across all providers when the
/// tab is [`PickerTab::Favorites`], otherwise the provider's list — the live
/// cache overriding the static catalog, mirroring the Electron picker.
fn picker_model_rows(
    providers: &[console_core::ProviderCatalogEntry],
    models_by_provider: &HashMap<String, Vec<console_core::Model>>,
    favorites: &HashSet<String>,
    active_tab: &PickerTab,
    query: &str,
) -> Vec<ModelRow> {
    let mut rows: Vec<ModelRow> = match active_tab {
        PickerTab::Favorites => providers
            .iter()
            .flat_map(|provider| {
                let models = models_by_provider
                    .get(&provider.name)
                    .map(Vec::as_slice)
                    .unwrap_or(&provider.models);
                models
                    .iter()
                    .filter(|model| favorites.contains(&format!("{}:{}", provider.name, model.id)))
                    .map(|model| {
                        (
                            provider.name.clone(),
                            provider.display_name.clone(),
                            model.clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect(),
        PickerTab::Provider(provider_name) => providers
            .iter()
            .find(|provider| &provider.name == provider_name)
            .map(|provider| {
                let models = models_by_provider
                    .get(&provider.name)
                    .map(Vec::as_slice)
                    .unwrap_or(&provider.models);
                models
                    .iter()
                    .map(|model| {
                        (
                            provider.name.clone(),
                            provider.display_name.clone(),
                            model.clone(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    let query = query.trim().to_lowercase();
    if !query.is_empty() {
        rows.retain(|(_, _, model)| model.id.to_lowercase().contains(&query));
    }
    rows
}

/// One model row of the picker list.
fn model_row(
    provider_id: &str,
    provider_display: &str,
    model: &console_core::Model,
    selected: bool,
    is_favorite: bool,
    on_select: Action,
    on_favorite: StringAction,
) -> View {
    let fav_provider = provider_id.to_string();
    let fav_model = model.id.clone();
    row()
        .id(format!("model-row-{}-{}", provider_id, model.id))
        .w_full()
        .shrink_0()
        .px(8.)
        .py(6.)
        .rounded(5.)
        .gap(8.)
        .items_center()
        .when(selected, |v| v.bg(token("console.overlay_strong")))
        .hover(|v| v.bg(token("console.overlay")))
        .on_click(move || on_select())
        .child(crate::icons::provider_app_icon(provider_id, 14.))
        .child(
            column()
                .grow()
                .min_w(0.)
                .child(
                    text(format_model_name(&model.id))
                        .text_size(12.)
                        .truncate()
                        .text_color(token("console.text")),
                )
                .child(
                    text(provider_display.to_string())
                        .text_size(10.5)
                        .text_color(token("console.text_ghost")),
                ),
        )
        .child(
            text(format_context_window(model.context_window as i64))
                .text_size(10.5)
                .text_color(token("console.text_ghost")),
        )
        .child(
            row()
                .id(format!("model-fav-{}-{}", provider_id, model.id))
                .p(2.)
                .text_color(if is_favorite {
                    warning()
                } else {
                    token("console.text_ghost").into()
                })
                .on_click(move || on_favorite(format!("{fav_provider}:{fav_model}")))
                .child(app_icon(IconName::Star, 13.)),
        )
}

/// Compact provider/model selector used by settings role configuration. The
/// GPUI version wrapped a `ContextMenuHandle` popover; zgx takes the open
/// signal the caller toggles. The search query is a plain field the caller
/// mirrors, as in the original.
pub struct ModelRolePicker {
    pub label: String,
    pub description: String,
    pub selected: Option<console_core::SelectedModel>,
    pub providers: Rc<[console_core::ProviderCatalogEntry]>,
    pub models_by_provider: Rc<HashMap<String, Vec<console_core::Model>>>,
    pub active_tab: PickerTab,
    pub favorites: Rc<HashSet<String>>,
    pub open: Signal<bool>,
    pub search_query: String,
    pub on_select: StringAction,
    pub on_clear: Option<Action>,
    pub on_tab: Rc<dyn Fn(PickerTab)>,
    pub on_favorite: StringAction,
}

impl ModelRolePicker {
    /// Move the picker's rail selection by `delta` tabs, wrapping at both
    /// ends. Favorites first, then the providers in catalog order. Port of
    /// the GPUI `cycle_picker_tab` (minus the menu-highlight reset and
    /// propagation stop, which belong to GPUI's dispatch stack).
    pub fn cycle_tab(&self, delta: isize) {
        let mut tabs = vec![PickerTab::Favorites];
        tabs.extend(
            self.providers
                .iter()
                .map(|provider| PickerTab::Provider(provider.name.clone())),
        );
        if tabs.is_empty() {
            return;
        }
        let position = tabs
            .iter()
            .position(|tab| *tab == self.active_tab)
            .unwrap_or(0);
        let len = tabs.len() as isize;
        let next = tabs[((position as isize + delta).rem_euclid(len)) as usize].clone();
        (self.on_tab)(next);
    }

    /// Trigger + popover panel.
    pub fn view(&self) -> View {
        let selected_text = self
            .selected
            .as_ref()
            .map(|model| {
                format!(
                    "{} / {}",
                    model.provider,
                    format_model_name(&model.model_id)
                )
            })
            .unwrap_or_else(|| "Not set".to_string());
        let trigger = row()
            .id("model-role-trigger")
            .w_full()
            .p(9.)
            .rounded(7.)
            .border_1()
            .border_color(token("console.border"))
            .bg(token("console.sidebar"))
            .gap(7.)
            .cursor(Cursor::Pointer)
            .when_some(
                self.selected.as_ref().map(|s| s.provider.clone()),
                |el, provider| el.child(crate::icons::provider_app_icon(&provider, 14.)),
            )
            .child(
                text(selected_text)
                    .grow()
                    .min_w(0.)
                    .text_size(12.5)
                    .text_color(if self.selected.is_some() {
                        token("console.text")
                    } else {
                        token("console.text_secondary")
                    }),
            )
            .child(
                text("▾")
                    .text_size(12.)
                    .text_color(token("console.text_tertiary")),
            );

        let rows = picker_model_rows(
            &self.providers,
            &self.models_by_provider,
            &self.favorites,
            &self.active_tab,
            &self.search_query,
        );
        let is_favorites_tab = self.active_tab == PickerTab::Favorites;
        let active_provider = match &self.active_tab {
            PickerTab::Favorites => None,
            PickerTab::Provider(name) => Some(name.clone()),
        };

        let mut rail = column()
            .w(48.)
            .shrink_0()
            .items_center()
            .gap(4.)
            .p(5.)
            .bg(token("console.canvas"))
            .child(
                row()
                    .id("picker-tab-favorites")
                    .w(36.)
                    .h(36.)
                    .rounded(6.)
                    .items_center()
                    .justify_center()
                    .when(is_favorites_tab, |v| v.bg(token("console.overlay_strong")))
                    .hover(|v| v.bg(token("console.overlay")))
                    .on_click({
                        let on_tab = self.on_tab.clone();
                        move || (on_tab)(PickerTab::Favorites)
                    })
                    .text_color(if is_favorites_tab {
                        token("console.text")
                    } else {
                        token("console.text_tertiary")
                    })
                    .child(app_icon(IconName::Star, 15.)),
            )
            .child(div().w(32.).h(1.).bg(token("console.border")));
        for provider in self.providers.iter() {
            let is_active = active_provider.as_deref() == Some(provider.name.as_str());
            let name = provider.name.clone();
            rail = rail.child(
                row()
                    .id(format!("picker-tab-{}", provider.name))
                    .w(36.)
                    .h(36.)
                    .rounded(6.)
                    .items_center()
                    .justify_center()
                    .when(is_active, |v| v.bg(token("console.overlay_strong")))
                    .hover(|v| v.bg(token("console.overlay")))
                    .on_click({
                        let on_tab = self.on_tab.clone();
                        move || (on_tab)(PickerTab::Provider(name.clone()))
                    })
                    .child(crate::icons::provider_app_icon(&provider.name, 18.)),
            );
        }

        let mut list = column().grow().min_w(0.).gap(2.).p(6.);
        if let Some(on_clear) = self.on_clear.clone() {
            let open = self.open.clone();
            list = list.child(
                row()
                    .id("picker-clear-option")
                    .px(8.)
                    .py(6.)
                    .rounded(5.)
                    .gap(7.)
                    .items_center()
                    .hover(|v| v.bg(token("console.overlay")))
                    .on_click(move || {
                        open.set(false);
                        on_clear();
                    })
                    .text_color(token("console.text_tertiary"))
                    .child(app_icon(IconName::X, 13.))
                    .child(
                        text("Not set")
                            .grow()
                            .text_size(12.)
                            .font_weight(500)
                            .text_color(token("console.text_secondary")),
                    ),
            );
        }
        for (provider_id, provider_display, model) in rows {
            let selected = self
                .selected
                .as_ref()
                .is_some_and(|s| s.provider == provider_id && s.model_id == model.id);
            let is_favorite = self
                .favorites
                .contains(&format!("{}:{}", provider_id, model.id));
            let open = self.open.clone();
            let on_select = self.on_select.clone();
            let provider_key = provider_id.clone();
            let model_key = model.id.clone();
            let on_favorite = self.on_favorite.clone();
            list = list.child(model_row(
                &provider_id,
                &provider_display,
                &model,
                selected,
                is_favorite,
                Rc::new(move || {
                    open.set(false);
                    on_select(format!("{provider_key}:{model_key}"));
                }),
                on_favorite,
            ));
        }

        let panel = row()
            .id("model-picker-panel")
            .w(460.)
            .h(360.)
            .rounded(12.)
            .bg(token("console.canvas"))
            .border_1()
            .border_color(token("console.border"))
            .overflow_hidden()
            .child(rail)
            .child(
                column()
                    .grow()
                    .min_w(0.)
                    .child(
                        row()
                            .h(34.)
                            .px(8.)
                            .items_center()
                            .text_size(11.)
                            .text_color(token("console.text_tertiary"))
                            .child(text("Search models…")),
                    )
                    .child(list),
            );

        let label = self.label.clone();
        let description = self.description.clone();
        popover(
            "model-role-picker",
            self.open.clone(),
            trigger.child(
                column()
                    .gap(1.)
                    .child(
                        text(label)
                            .text_size(13.)
                            .font_weight(500)
                            .text_color(token("console.text")),
                    )
                    .child(
                        text(description)
                            .text_size(11.5)
                            .text_color(token("console.text_secondary")),
                    ),
            ),
        )
        .child(panel)
    }
}
