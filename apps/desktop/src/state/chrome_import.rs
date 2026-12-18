//! Chrome import (Browser settings tab): profile fetch, one-shot import, and
//! the local follow-through — history into the browser store, cookies into
//! the webview.

use gpui::Context;

use crate::state::app::ConsoleDesktopApp;

/// Chrome import state for the Browser settings tab. Profiles come from the
/// server's local scan; the import is one round-trip whose history lands in the
/// browser store and whose cookies inject into the webview. Its own entity, so
/// a fetch or import repaints the settings page instead of the whole app.
#[derive(Default)]
pub struct ChromeImportSettings {
    pub profiles: Vec<console_core::types::ChromeProfile>,
    pub selected_profile: Option<usize>,
    pub profiles_loading: bool,
    pub importing: bool,
    pub status: Option<String>,
}

impl ConsoleDesktopApp {
    /// Load Chrome profiles from the server (the machine the daemon runs
    /// on). Called when the Browser tab is selected.
    pub fn fetch_chrome_profiles(&mut self, cx: &mut Context<Self>) {
        let started = self.chrome.update(cx, |chrome, cx| {
            if chrome.profiles_loading || chrome.importing {
                return false;
            }
            chrome.profiles_loading = true;
            cx.notify();
            true
        });
        if !started {
            return;
        }

        let server = self.settings_server_id();
        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let profiles = client.chrome.profiles().await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if !this.settings_still_shows(&server) {
                            return;
                        }
                        this.chrome.update(cx, |chrome, cx| {
                            chrome.profiles_loading = false;
                            match profiles {
                                Ok(list) => {
                                    // Keep the selection valid across refetches.
                                    let previous = chrome
                                        .selected_profile
                                        .and_then(|index| chrome.profiles.get(index).cloned());
                                    chrome.profiles = list;
                                    chrome.selected_profile = chrome
                                        .profiles
                                        .iter()
                                        .position(|p| Some(p) == previous.as_ref())
                                        .or(if chrome.profiles.is_empty() {
                                            None
                                        } else {
                                            Some(0)
                                        });
                                }
                                Err(error) => {
                                    log::warn!("Failed to fetch Chrome profiles: {error}");
                                    chrome.status =
                                        Some(format!("Could not load profiles: {error}"));
                                }
                            }
                            cx.notify();
                        });
                    });
                }
            });
        })
        .detach();
    }

    pub fn select_chrome_profile(&mut self, index: usize, cx: &mut Context<Self>) {
        self.chrome.update(cx, |chrome, cx| {
            chrome.selected_profile = Some(index);
            cx.notify();
        });
    }

    /// Run the import for the selected profile: server fetch, then on the
    /// main thread — where WKWebView lives — merge the history into the
    /// browser store and inject the cookies into the webview jar.
    pub fn import_chrome_profile(&mut self, cx: &mut Context<Self>) {
        let picked = self.chrome.update(cx, |chrome, cx| {
            if chrome.importing {
                return None;
            }
            let profile = chrome.profiles.get(chrome.selected_profile?)?;
            let picked = (profile.id.clone(), profile.name.clone());
            chrome.importing = true;
            chrome.status = Some(format!(
                "Importing from \"{}\"… (history, then cookies; macOS may ask for keychain access)",
                picked.1
            ));
            cx.notify();
            Some(picked)
        });
        let Some((profile_id, _)) = picked else {
            return;
        };

        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let imported = client.chrome.import(&profile_id, true, true).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.chrome.update(cx, |chrome, cx| {
                            chrome.importing = false;
                            match imported {
                                Ok(data) => {
                                    let visit_count = data.history.len();
                                    let (cookie_count, cookie_note) =
                                        crate::state::chrome_import::install(
                                            &data.history,
                                            &data.cookies,
                                        );
                                    chrome.status = Some(match cookie_note {
                                        None => format!(
                                            "Imported: {visit_count} Chrome visits ({} sites), {cookie_count} cookies.",
                                            console_ui::browser::browser_state::history_len()
                                        ),
                                        Some(error) => format!(
                                            "Imported {visit_count} Chrome visits ({} sites), but cookies could not be injected: {error}",
                                            console_ui::browser::browser_state::history_len()
                                        ),
                                    });
                                }
                                Err(error) => {
                                    chrome.status = Some(format!("Import failed: {error}"));
                                }
                            }
                            cx.notify();
                        });
                    });
                }
            });
            // The cookie store settles asynchronously; the read-back that
            // says what WebKit actually kept runs a couple of seconds later.
            // WebKit-only: the cookies module is macOS gated.
            #[cfg(target_os = "macos")]
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            #[cfg(target_os = "macos")]
            let _ = cx.update(|cx| {
                console_ui::browser::browser_state::cookies::log_cookie_jar();
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.sync_browser_cookies_to_server(cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Push all cookies from the local desktop browser jar to every connected
    /// server so each server's headless Chromium shares the user's logged-in
    /// sessions.
    pub(crate) fn sync_browser_cookies_to_server(&self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        {
            let servers: Vec<(String, String)> = self
                .environments
                .iter()
                .map(|e| (e.id.clone(), e.url.clone()))
                .collect();
            console_ui::browser::browser_state::cookies::read_all_cookies(move |cookies| {
                if cookies.is_empty() {
                    return;
                }
                // GPUI's background executor is not a Tokio runtime. The
                // request's `.timeout()` make reqwest call
                // `tokio::time::sleep`, which panics when polled there; this
                // callback runs on the main thread, where the runtime is
                // entered.
                tokio::spawn(async move {
                    for (env_id, url) in servers {
                        let client = super::environments::client_for_env(&env_id, &url).await;
                        match client.chrome.sync_browser_cookies(&cookies).await {
                            Ok(n) => {
                                log::info!("browser cookies: synced {n} cookies to {env_id}")
                            }
                            Err(err) => {
                                log::warn!("browser cookies: sync to {env_id} failed: {err}")
                            }
                        }
                    }
                });
            });
        }
        // The webview cookie jar only exists on macOS; elsewhere this is a no-op.
        let _ = cx;
    }
}

/// The main-thread half: history merges into the persistent store (also
/// feeding omnibox suggestions), cookies inject into the webview jar.
/// `None` note means injection succeeded (or there was nothing to inject).
pub(crate) fn install(
    history: &[console_core::browser_history::BrowserHistoryEntry],
    cookies: &[console_core::types::ChromeCookie],
) -> (usize, Option<String>) {
    console_ui::browser::browser_state::merge_history(history);
    if cookies.is_empty() {
        log::warn!(
            "chrome import: server returned no cookies (history entries: {})",
            history.len()
        );
        return (0, None);
    }
    match console_ui::browser::browser_state::inject_cookies(cookies) {
        Ok(count) => {
            log::info!(
                "chrome import: injected {count} cookies (history entries: {})",
                history.len()
            );
            (count, None)
        }
        Err(error) => (0, Some(error)),
    }
}

/// Startup: point the browser's suggestion source at the persisted history.
pub(crate) fn init_from_disk() {
    console_ui::browser::browser_state::reload_from_disk();
}
