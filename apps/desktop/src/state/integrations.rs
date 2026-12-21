//! Binary integration state for the Integrations settings page.
//!
//! Separate from state/github.rs, which is the PAT credential itself. This is
//! the *binary* side: whether the server box has tools like the `gh` CLI
//! installed for the agent to shell out to. The credential can be connected
//! while the binary is missing (and vice versa), so the two states must not
//! be merged.

use super::ConsoleDesktopApp;
use gpui::Context;

/// Integration rows for the Integrations page. Its own entity, so a refresh
/// repaints the settings page instead of the whole app.
#[derive(Default)]
pub struct IntegrationSettings {
    /// Binary integration rows from `/api/integrations` (gh CLI, ...). Empty
    /// with no error means "not fetched yet", not "none".
    pub rows: Vec<console_core::types::IntegrationStatus>,
    /// True while a refresh is in flight, so the button goes inert rather
    /// than stacking requests.
    pub loading: bool,
    /// Fetch failure text. Kept apart from the rows so a transient failure
    /// keeps the last known list instead of blanking the page.
    pub error: Option<String>,
}

impl ConsoleDesktopApp {
    /// Ask the server for the current integration rows.
    ///
    /// Runs on every Integrations tab open: detection is live server-side, so
    /// installing the binary then re-opening the tab flips the row with no
    /// restart. A failure keeps the last known rows and records the error
    /// beside them — blanking the page on a transient failure would read as
    /// "everything uninstalled".
    pub fn refresh_integrations(&mut self, cx: &mut Context<Self>) {
        if !self.begin_integration_call(cx) {
            return;
        }

        let client = self.client_for_selected_server();
        let server = self.settings_server_id();
        cx.spawn(async move |entity, cx| {
            let result = client.integrations.list().await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if !this.settings_still_shows(&server) {
                            return;
                        }
                        this.finish_integration_call(result, cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Install one integration via the server's official per-platform path.
    ///
    /// Shares the refresh busy/error flags: an install in flight makes
    /// Refresh inert too, and a failed install reads like a failed refresh —
    /// both mean "the rows may be stale". Success replaces the rows, so the
    /// button flips to Installed with no extra fetch.
    pub fn install_integration(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.begin_integration_call(cx) {
            return;
        }

        let client = self.client_for_selected_server();
        let id = id.to_string();
        cx.spawn(async move |entity, cx| {
            let result = client.integrations.install(&id).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| this.finish_integration_call(result, cx));
                }
            });
        })
        .detach();
    }

    /// Update one outdated integration to its latest release via the
    /// server. Shares the install busy/error flags and replaces the rows
    /// on success, so the Update button disappears when current.
    pub fn update_integration(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.begin_integration_call(cx) {
            return;
        }

        let client = self.client_for_selected_server();
        let id = id.to_string();
        cx.spawn(async move |entity, cx| {
            let result = client.integrations.update(&id).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| this.finish_integration_call(result, cx));
                }
            });
        })
        .detach();
    }

    fn begin_integration_call(&mut self, cx: &mut Context<Self>) -> bool {
        self.integrations.update(cx, |integrations, cx| {
            if integrations.loading {
                return false;
            }
            integrations.loading = true;
            integrations.error = None;
            cx.notify();
            true
        })
    }

    fn finish_integration_call<E: std::fmt::Display>(
        &mut self,
        result: Result<Vec<console_core::types::IntegrationStatus>, E>,
        cx: &mut Context<Self>,
    ) {
        self.integrations.update(cx, |integrations, cx| {
            integrations.loading = false;
            match result {
                Ok(rows) => {
                    integrations.rows = rows;
                    integrations.error = None;
                }
                Err(error) => integrations.error = Some(error.to_string()),
            }
            cx.notify();
        });
    }
}
