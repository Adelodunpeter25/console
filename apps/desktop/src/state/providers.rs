//! Each server's providers, live model lists and starred models, held side by
//! side keyed by server id.
//!
//! The static `models` embedded in `ProviderCatalogEntry` are the fallback until a
//! provider's live list lands. The copy saved last time fills the picker
//! first; it never counts as loaded, so the fresh data is always asked for.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use console_core::{Model, ProviderCatalogEntry, SelectedModel};
use console_ui::PickerTab;
use gpui::Context;

use super::app::ConsoleDesktopApp;
use super::autocomplete::FLOATING_AUTOCOMPLETE_KEY;
use crate::persistence::cache::SavedCatalog;

/// One server's model catalog. The shared parts are cloned per frame as a
/// refcount bump.
#[derive(Default)]
pub struct ModelCatalog {
    pub providers: Rc<[ProviderCatalogEntry]>,
    /// The providers the model pickers list: those not known to be logged out.
    pub offered: Rc<[ProviderCatalogEntry]>,
    pub models: Rc<HashMap<String, Vec<Model>>>,
    /// Starred models, keyed "provider:model".
    pub favorites: Rc<HashSet<String>>,
    /// The server itself has answered, as opposed to a saved copy.
    listed: bool,
    favorites_loaded: bool,
    fetched_models: HashSet<String>,
    /// Requests in flight, by number: a reply whose number is gone was
    /// overtaken by a credential change or a server change and is dropped.
    listing: Option<u64>,
    loading_favorites: Option<u64>,
    loading_models: HashMap<String, u64>,
    saved_copy_read: bool,
    unsaved: bool,
}

impl ModelCatalog {
    fn set_providers(&mut self, providers: Vec<ProviderCatalogEntry>) {
        self.offered = providers
            .iter()
            .filter(|p| p.connected != Some(false))
            .cloned()
            .collect();
        self.providers = Rc::from(providers);
    }

    /// False only when the server's own answer rules the model out.
    pub(crate) fn may_offer(&self, model: &SelectedModel) -> bool {
        if !self.listed {
            return true;
        }
        self.providers.iter().any(|p| p.name == model.provider)
            && (!self.fetched_models.contains(&model.provider)
                || self
                    .models
                    .get(&model.provider)
                    .is_none_or(|models| models.iter().any(|m| m.id == model.model_id)))
    }

    /// What to write to disk, when something changed since the last time.
    pub(crate) fn take_unsaved(&mut self) -> Option<SavedCatalog> {
        std::mem::take(&mut self.unsaved).then(|| SavedCatalog {
            providers: self.providers.to_vec(),
            models: self.models.as_ref().clone(),
            favorites: self.favorites.as_ref().clone(),
        })
    }

    /// Fill whatever the server has not answered yet from the saved copy.
    pub(crate) fn fill_from_saved(&mut self, saved: Option<SavedCatalog>) {
        // Once only: a later read could bring back a list dropped since.
        if std::mem::replace(&mut self.saved_copy_read, true) {
            return;
        }
        let Some(saved) = saved else { return };
        if !self.listed {
            self.set_providers(saved.providers);
        }
        if !self.favorites_loaded {
            self.favorites = Rc::new(saved.favorites);
        }
        let models = Rc::make_mut(&mut self.models);
        for (provider, list) in saved.models {
            models.entry(provider).or_insert(list);
        }
    }
}

impl ConsoleDesktopApp {
    pub(crate) fn catalog(&self, server_id: Option<&str>) -> &ModelCatalog {
        server_id
            .and_then(|id| self.catalogs.get(id))
            .unwrap_or(&self.empty_catalog)
    }

    /// The catalog of the server the settings pages show.
    pub(crate) fn settings_catalog(&self) -> &ModelCatalog {
        self.catalog(self.settings_server_id().as_deref())
    }

    /// The server whose models a pane offers: the one its prompts go to.
    pub(crate) fn catalog_server_for_pane(&self, pane_id: &str) -> Option<String> {
        let owner = match self.active_session_for_pane(pane_id) {
            Some(session_id) => self.env_id_for_session(&session_id),
            None => match self.pane_real_project_id(pane_id) {
                Some(project_id) => self
                    .projects_by_env
                    .iter()
                    .find(|(_, list)| list.iter().any(|p| p.id == project_id))
                    .map(|(server, _)| server.clone()),
                None => self
                    .workspace_chat()
                    .and_then(|(_, session_id)| self.env_id_for_session(session_id)),
            },
        };
        owner.or_else(|| self.starting_server_id())
    }

    pub(crate) fn floating_catalog_server(&self) -> Option<String> {
        self.floating_composer
            .server_id
            .clone()
            .or_else(|| self.starting_server_id())
    }

    pub(crate) fn catalog_server_for_owner(&self, owner: &str) -> Option<String> {
        if owner == FLOATING_AUTOCOMPLETE_KEY {
            self.floating_catalog_server()
        } else {
            self.catalog_server_for_pane(owner)
        }
    }

    fn next_catalog_request(&mut self) -> u64 {
        self.catalog_request_seq += 1;
        self.catalog_request_seq
    }

    /// Ask a server for whatever it has not answered yet. Cheap when nothing
    /// is missing, so every reconnect and picker open calls it.
    pub(crate) fn ensure_catalog(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let catalog = self.catalog(Some(server_id));
        let (listed, favorites_loaded) = (catalog.listed, catalog.favorites_loaded);
        if listed {
            self.load_missing_models(server_id, cx);
        } else {
            self.fetch_providers(server_id, cx);
        }
        if !favorites_loaded {
            self.fetch_favorites(server_id, cx);
        }
    }

    pub(crate) fn ensure_catalog_for_pane(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        if let Some(server_id) = self.catalog_server_for_pane(pane_id) {
            self.refresh_catalog(&server_id, cx);
        }
    }

    /// Like `ensure_catalog`, but also re-reads which providers are logged in,
    /// since that can change from another device.
    pub(crate) fn refresh_catalog(&mut self, server_id: &str, cx: &mut Context<Self>) {
        if self.catalog(Some(server_id)).listed {
            self.fetch_providers(server_id, cx);
        }
        self.ensure_catalog(server_id, cx);
    }

    /// Re-read the providers and favorites of the server the settings pages show.
    pub fn load_providers(&mut self, cx: &mut Context<Self>) {
        if let Some(server_id) = self.settings_server_id() {
            self.fetch_providers(&server_id, cx);
            self.fetch_favorites(&server_id, cx);
        }
    }

    fn fetch_providers(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let Some((url, request)) = self.begin_listing(server_id) else {
            return;
        };
        let server_id = server_id.to_string();
        cx.spawn(async move |entity, cx| {
            let client = super::environments::client_for_env(&server_id, &url).await;
            let result = client.providers.list().await;
            cx.update(|cx| {
                let Some(app) = entity.upgrade() else { return };
                app.update(cx, |this, cx| this.finish_listing(&server_id, request, result, cx));
            });
        })
        .detach();
    }

    /// Mark a provider list read in flight. None when one already is.
    pub(crate) fn begin_listing(&mut self, server_id: &str) -> Option<(String, u64)> {
        let url = self.env_url(server_id)?;
        let request = self.next_catalog_request();
        let catalog = self.catalogs.entry(server_id.to_string()).or_default();
        if catalog.listing.is_some() {
            return None;
        }
        catalog.listing = Some(request);
        Some((url, request))
    }

    pub(crate) fn finish_listing(
        &mut self,
        server_id: &str,
        request: u64,
        result: anyhow::Result<Vec<ProviderCatalogEntry>>,
        cx: &mut Context<Self>,
    ) {
        let Some(catalog) = self
            .catalogs
            .get_mut(server_id)
            .filter(|catalog| catalog.listing == Some(request))
        else {
            return;
        };
        catalog.listing = None;
        match result {
            Ok(providers) => {
                catalog.set_providers(providers);
                catalog.listed = true;
                catalog.unsaved = true;
                self.schedule_list_save(server_id, cx);
                self.adopt_default_model(server_id);
                self.revalidate_floating_model(server_id, None, cx);
                self.load_missing_models(server_id, cx);
            }
            Err(error) => {
                log::warn!("Failed to load providers from {server_id}: {error:#}");
                // With a saved copy on screen the picker still works.
                if catalog.providers.is_empty()
                    && self.settings_server_id().as_deref() == Some(server_id)
                {
                    self.set_error(format!("Unable to load providers and models: {error}"), cx);
                }
            }
        }
        cx.notify();
    }

    fn fetch_favorites(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let Some((url, request)) = self.begin_favorites(server_id) else {
            return;
        };
        let server_id = server_id.to_string();
        cx.spawn(async move |entity, cx| {
            let client = super::environments::client_for_env(&server_id, &url).await;
            let result = client.model_favorites.list().await;
            cx.update(|cx| {
                let Some(app) = entity.upgrade() else { return };
                app.update(cx, |this, cx| this.finish_favorites(&server_id, request, result, cx));
            });
        })
        .detach();
    }

    /// Mark a favorites read in flight. None when one already is.
    pub(crate) fn begin_favorites(&mut self, server_id: &str) -> Option<(String, u64)> {
        let url = self.env_url(server_id)?;
        let request = self.next_catalog_request();
        let catalog = self.catalogs.entry(server_id.to_string()).or_default();
        if catalog.loading_favorites.is_some() {
            return None;
        }
        catalog.loading_favorites = Some(request);
        Some((url, request))
    }

    pub(crate) fn finish_favorites(
        &mut self,
        server_id: &str,
        request: u64,
        result: anyhow::Result<Vec<console_core::ModelFavorite>>,
        cx: &mut Context<Self>,
    ) {
        let Some(catalog) = self
            .catalogs
            .get_mut(server_id)
            .filter(|catalog| catalog.loading_favorites == Some(request))
        else {
            return;
        };
        catalog.loading_favorites = None;
        match result {
            Ok(favorites) => {
                catalog.favorites = Rc::new(
                    favorites
                        .into_iter()
                        .map(|f| format!("{}:{}", f.provider, f.model_id))
                        .collect(),
                );
                catalog.favorites_loaded = true;
                catalog.unsaved = true;
                self.schedule_list_save(server_id, cx);
                cx.notify();
            }
            Err(error) => log::warn!("Failed to load favorites from {server_id}: {error:#}"),
        }
    }

    /// Give up reads begun for a batch the server could not take, and send
    /// them one by one instead.
    pub(crate) fn resend_catalog_reads(
        &mut self,
        server_id: &str,
        listing: Option<u64>,
        favorites: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if let Some(catalog) = self.catalogs.get_mut(server_id) {
            if listing.is_some() && catalog.listing == listing {
                catalog.listing = None;
                self.fetch_providers(server_id, cx);
            }
        }
        if let Some(catalog) = self.catalogs.get_mut(server_id) {
            if favorites.is_some() && catalog.loading_favorites == favorites {
                catalog.loading_favorites = None;
                self.fetch_favorites(server_id, cx);
            }
        }
    }

    fn load_missing_models(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let providers: Vec<String> = self
            .catalog(Some(server_id))
            .providers
            .iter()
            .map(|provider| provider.name.clone())
            .collect();
        self.load_models_for_providers(server_id, &providers, cx);
    }

    /// Fetch a provider's live model list, unless the server already gave it
    /// or the request is in flight. On failure whatever is on screen stays,
    /// and the next call tries again.
    pub(crate) fn load_models_for_provider(
        &mut self,
        server_id: &str,
        provider_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.load_models_for_providers(server_id, &[provider_id.to_string()], cx);
    }

    /// [`Self::load_models_for_provider`] for several providers, asked in one
    /// batch when the server can.
    fn load_models_for_providers(
        &mut self,
        server_id: &str,
        provider_ids: &[String],
        cx: &mut Context<Self>,
    ) {
        let Some(url) = self.env_url(server_id) else {
            return;
        };
        let request = self.next_catalog_request();
        let catalog = self.catalogs.entry(server_id.to_string()).or_default();
        let wanted: Vec<String> = provider_ids
            .iter()
            .filter(|id| {
                !catalog.fetched_models.contains(*id) && !catalog.loading_models.contains_key(*id)
            })
            .cloned()
            .collect();
        if wanted.is_empty() {
            return;
        }
        for provider_id in &wanted {
            catalog.loading_models.insert(provider_id.clone(), request);
        }
        let server_id = server_id.to_string();
        cx.spawn(async move |entity, cx| {
            let client = super::environments::client_for_env(&server_id, &url).await;
            let results = fetch_models(&client, &wanted).await;
            cx.update(|cx| {
                let Some(app) = entity.upgrade() else { return };
                app.update(cx, |this, cx| {
                    for (provider_id, result) in wanted.into_iter().zip(results) {
                        this.apply_provider_models(&server_id, provider_id, request, result, cx);
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn apply_provider_models(
        &mut self,
        server_id: &str,
        provider_id: String,
        request: u64,
        result: anyhow::Result<Vec<Model>>,
        cx: &mut Context<Self>,
    ) {
        let Some(catalog) = self
            .catalogs
            .get_mut(server_id)
            .filter(|catalog| catalog.loading_models.get(&provider_id) == Some(&request))
        else {
            return;
        };
        catalog.loading_models.remove(&provider_id);
        match result {
            // An empty list means "not logged in yet" or a failed
            // discovery, not a real catalog: counting it as loaded
            // would hide the models a login makes available.
            Ok(models) if !models.is_empty() => {
                Rc::make_mut(&mut catalog.models).insert(provider_id.clone(), models);
                catalog.fetched_models.insert(provider_id.clone());
                catalog.unsaved = true;
                self.schedule_list_save(server_id, cx);
                self.revalidate_floating_model(server_id, Some(&provider_id), cx);
            }
            // It does rule out a list saved from an earlier login.
            Ok(_) => {
                if catalog.models.contains_key(&provider_id) {
                    Rc::make_mut(&mut catalog.models).remove(&provider_id);
                    catalog.unsaved = true;
                    self.schedule_list_save(server_id, cx);
                }
            }
            Err(error) => {
                log::debug!("Failed to load {provider_id} models from {server_id}: {error:#}")
            }
        }
    }

    /// The starting server's first model is the default until one is chosen.
    fn adopt_default_model(&mut self, server_id: &str) {
        if self.starting_server_id().as_deref() != Some(server_id) {
            return;
        }
        let providers = self.catalog(Some(server_id)).offered.clone();
        let Some(first) = providers.first() else {
            return;
        };
        let tab_is_gone = match &self.active_picker_tab {
            PickerTab::Favorites => false,
            PickerTab::Provider(name) => !providers.iter().any(|p| &p.name == name),
        };
        if tab_is_gone {
            let tab = PickerTab::Provider(first.name.clone());
            self.active_picker_tab = tab.clone();
            if let Some(state) = self.workspace_pane_states.get_mut("pane-main") {
                state.active_picker_tab = tab;
            }
        }
        let default = first.models.first().map(|model| SelectedModel {
            provider: first.name.clone(),
            model_id: model.id.clone(),
        });
        if self.selected_model.is_none() {
            self.selected_model = default.clone();
        }
        if let Some(state) = self.workspace_pane_states.get_mut("pane-main")
            && state.selected_model.is_none()
        {
            state.selected_model = default;
        }
    }

    /// Drop one provider's model list, on screen and on disk, and ask again.
    /// Called after credential changes: the old list belongs to the old account.
    pub(crate) fn invalidate_provider_models(
        &mut self,
        server_id: Option<&str>,
        provider_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = server_id else { return };
        let Some(catalog) = self.catalogs.get_mut(server_id) else {
            return;
        };
        Rc::make_mut(&mut catalog.models).remove(provider_id);
        catalog.fetched_models.remove(provider_id);
        catalog.loading_models.remove(provider_id);
        catalog.unsaved = true;
        // A reply already in flight predates the credential change.
        catalog.listing = None;
        self.schedule_list_save(server_id, cx);
        self.fetch_providers(server_id, cx);
        self.load_models_for_provider(server_id, provider_id, cx);
    }

    pub fn toggle_model_favorite(
        &mut self,
        server_id: Option<String>,
        provider: String,
        model_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = server_id else { return };
        let key = format!("{}:{}", provider, model_id);
        let catalog = self.catalogs.entry(server_id.clone()).or_default();
        let favorites = Rc::make_mut(&mut catalog.favorites);
        let is_favorite = !favorites.remove(&key);
        if is_favorite {
            favorites.insert(key);
        }
        catalog.unsaved = true;
        self.schedule_list_save(&server_id, cx);
        let client = self.client_for_server(&server_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            if let Err(error) = client
                .model_favorites
                .set(
                    console_core::ModelFavorite { provider, model_id },
                    is_favorite,
                )
                .await
            {
                let message = format!("Unable to update model favorite: {error}");
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.set_error(message, cx);
                        });
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }
}

/// Each provider's live model list, in order: one batch request, or one
/// request per provider on a server without `/api/batch`.
async fn fetch_models(
    client: &console_core::ConsoleClient,
    provider_ids: &[String],
) -> Vec<anyhow::Result<Vec<Model>>> {
    use console_core::services::batch::batch_get;
    let paths: Vec<String> = provider_ids
        .iter()
        .map(|id| format!("/api/providers/{}/models", urlencoding::encode(id)))
        .collect();
    if provider_ids.len() > 1
        && let Ok(Some(replies)) = batch_get(client.transport(), &paths).await
    {
        let mut results = Vec::with_capacity(replies.len());
        for reply in replies {
            results.push(
                reply
                    .data::<console_core::ProviderModelsResponse>()
                    .await
                    .map(|data| data.models),
            );
        }
        return results;
    }
    futures::future::join_all(provider_ids.iter().map(|id| client.providers.get_models(id))).await
}
