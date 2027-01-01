use super::ConsoleDesktopApp;
use crate::new_project_dialog::NewProjectDialog;
use crate::settings_window::SettingsWindow;
use console_core::ConsoleSettings;
use console_ui::common::FileBrowser;
use gpui::{
    App, AppContext, Context, Entity, Window, WindowBounds, WindowOptions, point, px, size,
};
use std::rc::Rc;

impl ConsoleDesktopApp {
    /// The user picked a server for the settings pages. The data the pages hold
    /// belongs to one server, so it is emptied and re-read from the chosen one;
    /// a reply still in flight from the previous server is dropped when it lands
    /// (`settings_still_shows`), and its busy flag is reset here so it cannot
    /// block the new load.
    pub fn select_settings_server(&mut self, server_id: String, cx: &mut Context<Self>) {
        if self.selected_server_id.as_deref() == Some(server_id.as_str()) {
            return;
        }
        self.selected_server_id = Some(server_id);
        self.save_persisted_environments();
        // Emptied rather than left showing the previous server's under the new
        // name. Only the model catalogs are held per server.
        self.usage_reports = None;
        self.usage_last_fetched = None;
        self.usage_loading = false;
        self.usage_stats = None;
        self.usage_stats_loading = false;
        self.provider_credentials.update(cx, |creds, _| {
            creds.statuses.clear();
            creds.error = None;
        });
        self.github.update(cx, |github, _| {
            github.status = None;
            github.error = None;
        });
        self.integrations.update(cx, |integrations, _| {
            integrations.rows.clear();
            integrations.loading = false;
            integrations.error = None;
        });
        self.chrome.update(cx, |chrome, _| {
            chrome.profiles.clear();
            chrome.selected_profile = None;
            chrome.profiles_loading = false;
            chrome.status = None;
        });
        self.stt.update(cx, |stt, _| {
            stt.status = None;
            stt.error = None;
        });
        self.deleted_sessions.clear();
        self.trash_error = None;
        self.load_settings_pages_batched(cx);
        let server = self.settings_server_id();
        let client = self.client_for_selected_server();
        // The MCP list and the Chrome profiles belong to the settings window.
        if let Some(view) = self.settings_view.clone() {
            view.update(cx, |view, cx| view.reload_for_server_switch(server, client, cx));
        }
        cx.notify();
    }

    /// Each page's refresh, one by one.
    fn load_settings_pages(&mut self, cx: &mut Context<Self>) {
        self.refresh_auth_status(cx);
        self.refresh_stt_status(cx);
        self.refresh_deleted_sessions(cx);
        self.refresh_provider_credentials(cx);
        self.refresh_integrations(cx);
        self.refresh_github_status(cx);
        self.load_providers(cx);
        self.fetch_usage(cx);
        self.fetch_chrome_profiles(cx);
        let server = self.settings_server_id();
        let client = self.client_for_selected_server();
        cx.spawn(async move |this, cx| {
            let Ok(settings) = client.settings.get().await else {
                return;
            };
            cx.update(|cx| {
                let _ = this.update(cx, |app, cx| {
                    if app.settings_still_shows(&server) {
                        app.apply_settings(settings, cx);
                    }
                });
            });
        })
        .detach();
    }

    /// [`Self::load_settings_pages`] in one round trip. The busy flags each
    /// refresh keeps are set as it would; an older server without
    /// `/api/batch` gets the one-by-one refreshes instead.
    fn load_settings_pages_batched(&mut self, cx: &mut Context<Self>) {
        let Some(server_id) = self.settings_server_id() else {
            self.load_settings_pages(cx);
            return;
        };
        let server = Some(server_id.clone());
        let client = self.client_for_selected_server();
        let listing = self.begin_listing(&server_id).map(|(_, request)| request);
        let favorites = self.begin_favorites(&server_id).map(|(_, request)| request);
        self.usage_loading = true;
        self.integrations.update(cx, |integrations, _| {
            integrations.loading = true;
            integrations.error = None;
        });
        let chrome = self.chrome.update(cx, |chrome, _| {
            let start = !chrome.profiles_loading && !chrome.importing;
            chrome.profiles_loading |= start;
            start
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let replies = console_core::services::batch::batch_get(
                client.transport(),
                &SETTINGS_PAGE_PATHS.map(String::from),
            )
            .await;
            let pages = match replies {
                Ok(Some(replies)) => SettingsPages::read(replies).await,
                _ => None,
            };
            cx.update(|cx| {
                let _ = this.update(cx, |app, cx| {
                    if !app.settings_still_shows(&server) {
                        return;
                    }
                    match pages {
                        Some(pages) => {
                            app.apply_settings_pages(&server_id, pages, listing, favorites, chrome, cx)
                        }
                        None => {
                            app.usage_loading = false;
                            app.integrations.update(cx, |integrations, _| integrations.loading = false);
                            if chrome {
                                app.chrome.update(cx, |chrome, _| chrome.profiles_loading = false);
                            }
                            app.resend_catalog_reads(&server_id, listing, favorites, cx);
                            app.load_settings_pages(cx);
                        }
                    }
                });
            });
        })
        .detach();
    }

    fn apply_settings_pages(
        &mut self,
        server_id: &str,
        pages: SettingsPages,
        listing: Option<u64>,
        favorites: Option<u64>,
        chrome: bool,
        cx: &mut Context<Self>,
    ) {
        if let Ok(status) = pages.auth {
            self.auth.update(cx, |auth, cx| {
                auth.status = Some(status);
                cx.notify();
            });
        }
        self.stt.update(cx, |stt, cx| {
            match pages.stt {
                Ok(status) => {
                    stt.status = Some(status);
                    stt.error = None;
                }
                Err(error) => stt.error = Some(error.to_string()),
            }
            cx.notify();
        });
        if let Ok(list) = pages.deleted {
            self.deleted_sessions = list;
        }
        self.apply_chat_moves(server_id, pages.remote, pages.moved, cx);
        self.provider_credentials.update(cx, |creds, cx| {
            match pages.credentials {
                Ok(statuses) => {
                    creds.statuses = statuses.providers;
                    creds.error = None;
                }
                Err(error) => creds.error = Some(error.to_string()),
            }
            cx.notify();
        });
        self.integrations.update(cx, |integrations, cx| {
            integrations.loading = false;
            match pages.integrations {
                Ok(data) => {
                    integrations.rows = data.integrations;
                    integrations.error = None;
                }
                Err(error) => integrations.error = Some(error.to_string()),
            }
            cx.notify();
        });
        self.github.update(cx, |github, cx| {
            match pages.github {
                Ok(status) => {
                    github.status = Some(status);
                    github.error = None;
                }
                Err(error) => github.error = Some(error.to_string()),
            }
            cx.notify();
        });
        if let Some(request) = listing {
            self.finish_listing(server_id, request, pages.providers, cx);
        }
        if let Some(request) = favorites {
            self.finish_favorites(server_id, request, pages.favorites, cx);
        }
        self.usage_loading = false;
        match pages.usage {
            Ok(reports) => {
                self.usage_reports = Some(Rc::new(reports));
                self.usage_last_fetched = Some(std::time::SystemTime::now());
            }
            Err(error) => log::error!("Failed to fetch usage quota: {error}"),
        }
        if let Ok(settings) = pages.settings {
            self.apply_settings(settings, cx);
        }
        if chrome {
            self.chrome.update(cx, |chrome, cx| {
                chrome.profiles_loading = false;
                match pages.chrome {
                    Ok(list) => {
                        chrome.selected_profile = (!list.is_empty()).then_some(0);
                        chrome.profiles = list;
                    }
                    Err(error) => {
                        log::warn!("Failed to fetch Chrome profiles: {error}");
                        chrome.status = Some(format!("Could not load profiles: {error}"));
                    }
                }
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Reload every server-backed page after a change that is not a pick, such
    /// as a saved server being edited.
    pub fn refresh_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(persisted) = crate::persistence::store::load_environments() {
            self.init_environments(Some(persisted), cx);
        }
        self.refresh_auth_status(cx);
        // The Usage page reads a key provider signed-in from this, so it loads
        // here too, not only from the Providers/Usage tabs.
        self.refresh_provider_credentials(cx);
        // The composer's mic button reads this without the Providers page, so
        // it loads here too, not only from the settings tab.
        self.refresh_stt_status(cx);
        self.refresh_deleted_sessions(cx);
        self.load_projects(cx);
        self.load_sessions(cx);
        self.load_providers(cx);
        self.fetch_usage(cx);
        // The project menu's GitHub section reads this list; fetching here
        // means it is ready the first time the menu opens.
        self.refresh_github_repos(cx);

        let client = self.client_for_selected_server();
        cx.spawn(async move |this, cx| {
            let Ok(settings) = client.settings.get().await else {
                return;
            };
            cx.update(|cx| {
                let _ = this.update(cx, |app, cx| {
                    app.apply_settings(settings, cx);
                });
            });
        })
        .detach();
    }

    fn apply_settings(&mut self, settings: ConsoleSettings, cx: &mut Context<Self>) {
        if let Some(settings_view) = &self.settings_view {
            settings_view.update(cx, |view, cx| view.apply_model_settings(&settings, cx));
        }
        cx.notify();
    }

    pub fn save_model_settings(&mut self, settings: ConsoleSettings, cx: &mut Context<Self>) {
        let client = self.client_for_selected_server();
        let Some(settings_view) = self.settings_view.clone() else {
            return;
        };

        settings_view.update(cx, |view, cx| {
            view.model_saving = true;
            view.model_error = None;
            cx.notify();
        });

        cx.spawn(async move |_, cx| {
            let result = client.settings.update(&settings).await;
            cx.update(|cx| match result {
                Ok(saved_settings) => {
                    settings_view.update(cx, |view, cx| {
                        view.model_saving = false;
                        view.apply_model_settings(&saved_settings, cx);
                        view.model_error = None;
                        cx.notify();
                    });
                    crate::window::broadcast_settings_refresh(cx);
                }
                Err(error) => {
                    settings_view.update(cx, |view, cx| {
                        view.model_saving = false;
                        view.model_error = Some(error.to_string());
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    pub fn get_or_create_settings_view(
        &mut self,
        tab: console_ui::settings::SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SettingsWindow> {
        if let Some(view) = &self.settings_view {
            return view.clone();
        }

        let app_weak = cx.entity().downgrade();
        let client = self.client_for_selected_server();
        let handles = crate::settings_window::SettingsStateHandles {
            github: self.github.clone(),
            provider_credentials: self.provider_credentials.clone(),
            stt: self.stt.clone(),
            integrations: self.integrations.clone(),
            chrome: self.chrome.clone(),
            update: self.update.clone(),
            auth: self.auth.clone(),
            account: self.account.clone(),
        };
        let view = cx.new(|cx| SettingsWindow::new(app_weak, client, tab, handles, window, cx));
        self.settings_view = Some(view.clone());
        view
    }

    /// Open the settings, or close them if they are already open.
    ///
    /// The settings take over the window rather than opening as a tab: they
    /// are a place you go to, not something you read next to a chat.
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.close_settings(window, cx);
            return;
        }
        self.open_settings_tab(console_ui::settings::SettingsTab::Account, window, cx);
    }

    /// Open the settings on a given tab, taking over the window.
    pub fn open_settings_tab(
        &mut self,
        tab: console_ui::settings::SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match tab {
            console_ui::settings::SettingsTab::Usage => {
                self.fetch_usage(cx);
                // A key provider's usage card reads "signed in" from whether a
                // key is stored, so the credential status has to be current.
                self.refresh_provider_credentials(cx);
            }
            console_ui::settings::SettingsTab::Account => self.refresh_account(cx),
            console_ui::settings::SettingsTab::Integrations => self.refresh_integrations(cx),
            console_ui::settings::SettingsTab::Providers => {
                self.refresh_github_status(cx);
                self.refresh_provider_credentials(cx);
                self.refresh_stt_status(cx);
            }
            _ => {}
        }
        self.refresh_auth_status(cx);
        self.refresh_deleted_sessions(cx);

        let server = self.settings_server_id();
        let client = self.client_for_selected_server();
        let settings_view = self.get_or_create_settings_view(tab, window, cx);
        settings_view.update(cx, |view, cx| {
            view.set_tab(tab, server, client, cx);
        });

        self.settings_open = true;
        self.sync_workspace_webviews(cx);
        // The workspace is unmounted while the settings are open, so the
        // composer that had the focus goes with it. The settings take the
        // focus instead, or the window root would swallow every keystroke.
        let focus = settings_view.read(cx).settings_focus_handle();
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Close the settings and give the window back to the workspace.
    pub fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_open {
            return;
        }
        self.settings_open = false;
        // The settings can turn moving chats on and off.
        for env_id in self
            .environments
            .iter()
            .map(|e| e.id.clone())
            .collect::<Vec<_>>()
        {
            self.refresh_chat_moves(&env_id, cx);
        }
        self.sync_workspace_webviews(cx);
        // A modal that was open on top of the settings goes with them: it
        // belongs to a view that is no longer on screen. Deferred: GPUI holds
        // the settings view borrowed while it dispatches a click raised inside
        // it (e.g. the "Add Project" button), and a re-entrant `view.update`
        // here panics on the double borrow.
        if let Some(view) = &self.settings_view {
            let weak_view = view.downgrade();
            cx.defer(move |cx| {
                if let Some(view) = weak_view.upgrade() {
                    view.update(cx, |view, cx| view.close_modals(cx));
                }
            });
        }
        // The composer had the focus before the settings took the window, so
        // it gets it back: the user lands where they left off.
        let focus = self.active_composer_input().read(cx).focus();
        window.focus(&focus, cx);
        cx.notify();
    }

    /// File ▸ New Project… — open (or focus) the new-project dialog.
    ///
    /// Opens as its own window rather than an overlay: the server call is
    /// synchronous and a slow clone must not block the main window. Reopening
    /// focuses the existing dialog so repeated menu clicks cannot stack
    /// copies of it.
    pub fn open_new_project_dialog(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.new_project_dialog_handle
            && cx
                .update_window(handle, |_root, window, _cx| window.activate_window())
                .is_ok()
        {
            return;
        }

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui::Bounds {
                origin: point(px(180.0), px(160.0)),
                size: size(px(620.0), px(560.0)),
            })),
            titlebar: Some(crate::window::titlebar_options(Some("New Project".into()))),
            ..Default::default()
        };

        let entity = cx.entity();
        let app_entity = cx.entity().downgrade();

        cx.defer(move |cx| {
            let window_task = cx.open_window(options, |window, cx| {
                cx.new(|cx| NewProjectDialog::new(app_entity, window, cx))
            });

            cx.spawn(async move |cx| {
                if let Ok(h) = window_task.await {
                    // The weak view lets the folder chooser report its choice back
                    // without the dialog having to hold a window handle.
                    let dialog_view = h.entity(cx).ok().map(|view| view.downgrade());
                    entity.update(cx, |this, _cx| {
                        this.new_project_dialog_handle = Some(h.into());
                        this.new_project_dialog_view = dialog_view;
                    });
                }
            })
            .detach();
        });
    }

    /// Close the new-project dialog. Safe to call when it is not open, so the
    /// success path can end with it unconditionally.
    pub fn close_new_project_dialog(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.new_project_dialog_handle.take() {
            self.new_project_dialog_view = None;
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_root, window, _cx| {
                    window.remove_window();
                });
            });
        }
    }

    /// Open the folder chooser on behalf of the New Project dialog.
    ///
    /// Its own window rather than an overlay, and the dialog is explicitly
    /// re-activated afterwards so the chooser cannot end up buried behind it —
    /// the bug an in-window overlay had. The New Project dialog stays open
    /// behind; only the chooser closes.
    pub fn open_file_browser(
        &mut self,
        start_path: Option<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Already open: just bring it forward rather than stacking copies.
        if let Some(handle) = self.file_browser_window_handle
            && cx
                .update_window(handle, |_root, window, _cx| window.activate_window())
                .is_ok()
        {
            return;
        }

        let Some(dialog) = self.new_project_dialog_view.clone() else {
            // No dialog to report back to; opening a chooser would be a dead end.
            return;
        };

        let app_entity = cx.entity().downgrade();
        let client = self.client_for_selected_server();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui::Bounds {
                origin: point(px(280.0), px(240.0)),
                size: size(px(620.0), px(560.0)),
            })),
            titlebar: Some(crate::window::titlebar_options(Some(
                "Choose a folder".into(),
            ))),
            ..Default::default()
        };

        let this_entity = cx.entity();

        cx.defer(move |cx| {
            let window_task = cx.open_window(options, move |window, cx| {
                let on_choose: Rc<dyn Fn(String, &mut Window, &mut App)> = {
                    let dialog = dialog.clone();
                    let app = app_entity.clone();
                    Rc::new(move |path, window, cx| {
                        if let Some(dialog) = dialog.upgrade() {
                            dialog.update(cx, |this, cx| this.set_parent_dir(path, cx));
                        }
                        let dialog_handle = app.upgrade().and_then(|app| {
                            app.update(cx, |this, _cx| {
                                this.file_browser_window_handle = None;
                                this.new_project_dialog_handle
                            })
                        });
                        // Hand focus back to the dialog before removing this
                        // window, and defer teardown out of event dispatch so
                        // AppKit never invalidates TouchBar KVO on a dead key window.
                        window.defer(cx, move |window, cx| {
                            if let Some(handle) = dialog_handle {
                                let _ = cx.update_window(handle, |_r, dialog_win, _c| {
                                    dialog_win.activate_window()
                                });
                            }
                            window.remove_window();
                        });
                    })
                };

                let on_cancel: Rc<dyn Fn(&mut Window, &mut App)> = {
                    let app = app_entity.clone();
                    Rc::new(move |window, cx| {
                        let dialog_handle = app.upgrade().and_then(|app| {
                            app.update(cx, |this, _cx| {
                                this.file_browser_window_handle = None;
                                this.new_project_dialog_handle
                            })
                        });
                        window.defer(cx, move |window, cx| {
                            if let Some(handle) = dialog_handle {
                                let _ = cx.update_window(handle, |_r, dialog_win, _c| {
                                    dialog_win.activate_window()
                                });
                            }
                            window.remove_window();
                        });
                    })
                };

                cx.new(|cx| {
                    let mut browser =
                        FileBrowser::new(client.clone(), on_choose, on_cancel, window, cx);
                    browser.open(start_path.clone(), cx);
                    browser
                })
            });

            cx.spawn(async move |cx| {
                if let Ok(h) = window_task.await {
                    this_entity.update(cx, |this, _cx| {
                        this.file_browser_window_handle = Some(h.into());
                    });
                }
            })
            .detach();
        });
    }

    /// Close the folder chooser, leaving the New Project dialog untouched.
    pub fn close_file_browser(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.file_browser_window_handle.take() {
            cx.defer(move |cx| {
                let _ = cx.update_window(handle, |_root, window, _cx| {
                    window.remove_window();
                });
            });
        }
    }
}

/// What the settings pages read from a server, in [`SettingsPages`] order.
const SETTINGS_PAGE_PATHS: [&str; 13] = [
    "/api/auth/status",
    "/api/stt/status",
    "/api/sessions?onlyDeleted=true",
    "/api/remote-servers",
    "/api/sessions/moved",
    "/api/providers/credentials",
    "/api/integrations",
    "/api/auth/github/status",
    "/api/providers",
    "/api/model-favorites",
    "/api/usage",
    "/api/settings",
    "/api/chrome/profiles",
];

struct SettingsPages {
    auth: anyhow::Result<console_core::types::AuthStatusResponse>,
    stt: anyhow::Result<console_core::types::SttStatus>,
    deleted: anyhow::Result<Vec<console_core::SessionListItem>>,
    remote: anyhow::Result<Option<console_core::services::RemoteAccessStatus>>,
    moved: anyhow::Result<Option<Vec<console_core::services::MovedChat>>>,
    credentials: anyhow::Result<console_core::types::ProviderCredentialStatuses>,
    integrations: anyhow::Result<console_core::types::IntegrationsResponse>,
    github: anyhow::Result<console_core::types::GitHubAuthStatus>,
    providers: anyhow::Result<Vec<console_core::ProviderCatalogEntry>>,
    favorites: anyhow::Result<Vec<console_core::ModelFavorite>>,
    usage: anyhow::Result<
        std::collections::HashMap<String, Option<console_core::types::UsageReport>>,
    >,
    settings: anyhow::Result<ConsoleSettings>,
    chrome: anyhow::Result<Vec<console_core::types::ChromeProfile>>,
}

impl SettingsPages {
    async fn read(replies: Vec<console_core::services::batch::BatchReply>) -> Option<Self> {
        let [
            auth,
            stt,
            deleted,
            remote,
            moved,
            credentials,
            integrations,
            github,
            providers,
            favorites,
            usage,
            settings,
            chrome,
        ] = replies.try_into().ok()?;
        Some(Self {
            auth: auth.data().await,
            stt: stt.data().await,
            deleted: deleted.data().await,
            remote: remote.json_if_found().await,
            moved: moved.data_if_found().await,
            credentials: credentials.data().await,
            integrations: integrations.data().await,
            github: github.data().await,
            providers: providers.data().await,
            favorites: favorites.data().await,
            usage: usage.data().await,
            settings: settings.data().await,
            chrome: chrome.data().await,
        })
    }
}
