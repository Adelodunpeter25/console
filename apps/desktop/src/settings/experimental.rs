//! Experimental settings tab: the features the shown server offers.

use std::rc::Rc;

use console_core::ConsoleClient;
use console_core::services::{
    ExperimentalFeature, experimental_features, set_experimental_feature,
};
use console_ui::settings::ExperimentalPage;
use gpui::{App, Context, IntoElement, Window};

use crate::settings_window::SettingsWindow;

const SAVED_COPIES: &str = "showSavedCopies";

#[derive(Default)]
pub struct ExperimentalTabState {
    features: Option<Vec<ExperimentalFeature>>,
    /// The client the list came from, so a change cannot reach another server.
    client: Option<ConsoleClient>,
    loading: bool,
    /// The one toggle change still running, and any tapped while it ran.
    toggles: console_ui::settings::PendingToggle,
    error: Option<String>,
    /// Tells a reply that is still wanted from one that came too late.
    revision: u64,
}

impl ExperimentalTabState {
    /// Forget the previous server's features.
    pub fn clear(&mut self) {
        *self = Self {
            revision: self.revision + 1,
            ..Self::default()
        };
    }

    pub fn fetch(&mut self, client: ConsoleClient, cx: &mut Context<SettingsWindow>) {
        if self.toggles.pending.is_some() {
            return;
        }
        self.error = None;
        self.request(client, None, cx);
    }

    fn toggle(&mut self, id: String, enabled: bool, cx: &mut Context<SettingsWindow>) {
        if id == SAVED_COPIES {
            crate::persistence::cache::set_shows_saved_copies(enabled);
            cx.notify();
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        // Flip the tapped row now; the answer below replaces the list, or a failed read reverts it.
        for feature in self.features.iter_mut().flatten() {
            if feature.id == id {
                feature.enabled = enabled;
            }
        }
        if self.toggles.begin(id.clone(), enabled).is_none() {
            cx.notify();
            return;
        }
        self.error = None;
        self.request(client, Some((id, enabled)), cx);
    }

    fn request(
        &mut self,
        client: ConsoleClient,
        change: Option<(String, bool)>,
        cx: &mut Context<SettingsWindow>,
    ) {
        self.revision += 1;
        self.loading = true;
        self.client = Some(client.clone());
        cx.notify();
        let revision = self.revision;
        cx.spawn(async move |entity, cx| {
            let transport = client.transport();
            let mut error = None;
            let answer = match &change {
                None => experimental_features(transport).await,
                Some((id, enabled)) => {
                    match set_experimental_feature(transport, id, *enabled).await {
                        // The change may have been saved even so: ask.
                        Err(failed) => {
                            error = Some(failed.to_string());
                            experimental_features(transport).await
                        }
                        saved => saved,
                    }
                }
            };
            let _ = entity.update(cx, |window: &mut SettingsWindow, cx| {
                let state = &mut window.experimental;
                if state.revision != revision {
                    return;
                }
                state.loading = false;
                state.toggles.pending = None;
                state.error = error;
                match answer {
                    Ok(features) => {
                        // Saved after all, so there is nothing to report.
                        if let Some((id, enabled)) = change
                            && features
                                .iter()
                                .flatten()
                                .any(|f| f.id == id && f.enabled == enabled)
                        {
                            state.error = None;
                        }
                        state.features = features;
                    }
                    Err(failed) => {
                        state.features = None;
                        state.error.get_or_insert(failed.to_string());
                    }
                }
                cx.notify();
                if let Some((next_id, next_enabled)) = state.toggles.finish() {
                    state.toggle(next_id, next_enabled, cx);
                }
            });
        })
        .detach();
    }

    pub fn render_tab(&self, cx: &mut Context<SettingsWindow>) -> gpui::AnyElement {
        let entity = cx.entity();
        ExperimentalPage {
            features: self.features.clone(),
            device_features: vec![ExperimentalFeature {
                id: SAVED_COPIES.to_string(),
                name: "Keep copies of chats on this device".to_string(),
                description: "Keeps the chat lists and opened chats on this device so they show instantly and only changes download. While off nothing is kept between launches, and reopening a chat this session still downloads only what changed.".to_string(),
                enabled: crate::persistence::cache::shows_saved_copies(),
            }],
            loading: self.loading || self.client.is_none(),
            pending: self.toggles.pending.clone(),
            error: self.error.clone(),
            on_toggle: Rc::new(
                move |id: String, enabled: bool, _: &mut Window, cx: &mut App| {
                    entity.update(cx, |window: &mut SettingsWindow, cx| {
                        window.experimental.toggle(id, enabled, cx)
                    });
                },
            ),
        }
        .into_any_element()
    }
}
