use crate::state::ConsoleDesktopApp;
use console_core::Prompt;
use console_ui::input::ComposerInput;
use console_ui::settings::{
    BrowserPage, BrowserProfileRow, DeletedChatsPage, IntegrationsPage, KeybindingsPage,
    ModelsPage, ProjectsPage, ProvidersPage, SettingsShell, SettingsTab, SyncItem, SyncItemModal,
    SyncRow, UpdatesPage, UsagePage, kit,
};
use console_ui::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, WeakEntity, Window, div,
};
use std::rc::Rc;

pub struct SettingsWindow {
    app: WeakEntity<ConsoleDesktopApp>,
    active_tab: SettingsTab,
    focus_handle: FocusHandle,
    model_vision_input: Entity<ComposerInput>,
    model_smol_input: Entity<ComposerInput>,
    model_menus: [console_ui::ContextMenuHandle; 2],
    model_searches: [Entity<ComposerInput>; 2],
    model_tabs: [console_ui::PickerTab; 2],
    keybindings_search: Entity<ComposerInput>,
    pub(crate) model_saving: bool,
    pub(crate) model_error: Option<String>,
    pub(crate) mcp: crate::settings::mcp::McpTabState,
    pub(crate) prompts: crate::settings::prompts::PromptTabState,
    pub(crate) experimental: crate::settings::experimental::ExperimentalTabState,
    github_token_input: Entity<ComposerInput>,
    /// Cloudflare account ID for the speech-to-text form. Created up front
    /// like the other settings inputs, so entity identity is stable across
    /// renders and a half-typed id survives keystrokes.
    stt_account_input: Entity<ComposerInput>,
    /// Cloudflare API token for the speech-to-text form. Cleared the moment
    /// the pair is submitted (see on_stt_submit), which is what keeps the
    /// credential from lingering client-side.
    stt_token_input: Entity<ComposerInput>,
    rename_input: Entity<ComposerInput>,
    server_rename_input: Entity<ComposerInput>,
    add_server_name_input: Entity<ComposerInput>,
    server_page_open: bool,
    /// One key field per key-taking provider, created lazily: the catalog
    /// arrives from the server, so the set is not known when the window is
    /// built. A field per provider rather than one shared, because a key typed
    /// for one row must never be submittable against another.
    api_key_inputs: std::collections::HashMap<String, Entity<ComposerInput>>,
    /// True while the rename dialog is open. Mirrored from the app state
    /// (where the form lives) by the observe above, because `modal_open`
    /// must not read the app entity from inside app-keyed event callbacks.
    rename_form_open: bool,
    /// Same mirror for the speech-to-text Connect dialog.
    stt_form_open: bool,
    /// Same mirror for the Account tab's dialogs.
    account_dialog_open: bool,
    _subscriptions: Vec<gpui::Subscription>,
}

/// The app's settings entities, cloned out by the caller so the window can
/// watch them without reading the app entity while it is being updated.
pub(crate) struct SettingsStateHandles {
    pub github: Entity<crate::state::GithubSettings>,
    pub provider_credentials: Entity<crate::state::ProviderCredentialSettings>,
    pub stt: Entity<crate::state::SttSettings>,
    pub integrations: Entity<crate::state::IntegrationSettings>,
    pub chrome: Entity<crate::state::ChromeImportSettings>,
    pub update: Entity<crate::state::UpdateSettings>,
    pub auth: Entity<crate::state::ProviderAuthSettings>,
    pub account: Entity<crate::state::AccountState>,
}

impl SettingsWindow {
    pub fn new(
        app: WeakEntity<ConsoleDesktopApp>,
        client: console_core::ConsoleClient,
        initial_tab: SettingsTab,
        handles: SettingsStateHandles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = app.upgrade().map(|app_entity| {
            cx.observe(&app_entity, |this, app, cx| {
                // Snapshot the rename-dialog and STT-dialog open states:
                // `modal_open` runs inside event callbacks keyed to the app
                // entity, where reading the app entity through the map would
                // panic with "already being updated".
                this.rename_form_open = app.read(cx).auth.read(cx).rename_form.is_some();
                this.stt_form_open = app.read(cx).stt.read(cx).form_open;
                cx.notify();
            })
        });

        // The GitHub row repaints from its own entity, so a status fetch no
        // longer has to notify the whole app to reach this page.
        // The handles come from the caller: the app entity is mid-update while
        // it builds this window, so reading it here would panic.
        let github_subscription = Some(cx.observe(&handles.github, |_, _, cx| cx.notify()));
        let credentials_subscription =
            Some(cx.observe(&handles.provider_credentials, |_, _, cx| cx.notify()));
        let stt_subscription = Some(cx.observe(&handles.stt, |this, stt, cx| {
            // The dialog's open flag is mirrored for `modal_open`, which
            // cannot read the app entity from inside its own callbacks.
            this.stt_form_open = stt.read(cx).form_open;
            cx.notify();
        }));
        let integrations_subscription =
            Some(cx.observe(&handles.integrations, |_, _, cx| cx.notify()));
        let chrome_subscription = Some(cx.observe(&handles.chrome, |_, _, cx| cx.notify()));
        let update_subscription = Some(cx.observe(&handles.update, |_, _, cx| cx.notify()));
        let account_subscription = Some(cx.observe(&handles.account, |this, account, cx| {
            let account = account.read(cx);
            this.account_dialog_open = account.add_server.is_some()
                || account.rename_server.is_some()
                || account.selected_prompt().is_some()
                || account.selected_skill().is_some();
            this.server_page_open = account
                .open_server
                .as_ref()
                .is_some_and(|id| account.servers.iter().any(|s| &s.id == id));
            cx.notify();
        }));
        let auth_subscription = Some(cx.observe(&handles.auth, |this, auth, cx| {
            // Mirrored for `modal_open`, like the speech-to-text dialog.
            this.rename_form_open = auth.read(cx).rename_form.is_some();
            cx.notify();
        }));

        let model_vision_input = cx.new(|cx| {
            ComposerInput::new(window, cx).placeholder("provider/model or leave blank to not set")
        });
        let model_smol_input = cx.new(|cx| {
            ComposerInput::new(window, cx).placeholder("provider/model or leave blank to not set")
        });

        let vision_for_load = model_vision_input.clone();
        let smol_for_load = model_smol_input.clone();
        let client_for_load = client;
        cx.spawn(async move |_, cx| {
            if let Ok(settings) = client_for_load.settings.get().await {
                cx.update(|cx| {
                    vision_for_load.update(cx, |input, cx| {
                        input.set_content(
                            settings
                                .model_roles
                                .as_ref()
                                .and_then(|roles| roles.vision.clone())
                                .unwrap_or_default(),
                            cx,
                        )
                    });
                    smol_for_load.update(cx, |input, cx| {
                        input.set_content(
                            settings
                                .model_roles
                                .as_ref()
                                .and_then(|roles| roles.smol.clone())
                                .unwrap_or_default(),
                            cx,
                        )
                    });
                });
            }
        })
        .detach();

        let model_menus = [
            console_ui::ContextMenuHandle::new(cx),
            console_ui::ContextMenuHandle::new(cx),
        ];
        let model_searches = [
            cx.new(|cx| {
                ComposerInput::new(window, cx)
                    .search_field()
                    .placeholder("Search models...")
            }),
            cx.new(|cx| {
                ComposerInput::new(window, cx)
                    .search_field()
                    .placeholder("Search models...")
            }),
        ];
        let focus_handle = cx.focus_handle();

        let keybindings_search = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Filter shortcuts (e.g. \"browser\", \"composer\", \"cmd+r\")...")
        });

        let mut subscriptions = Vec::new();
        subscriptions.extend(subscription);
        subscriptions.extend(github_subscription);
        subscriptions.extend(credentials_subscription);
        subscriptions.extend(stt_subscription);
        subscriptions.extend(auth_subscription);
        subscriptions.extend(account_subscription);
        subscriptions.extend(update_subscription);
        subscriptions.extend(chrome_subscription);
        subscriptions.extend(integrations_subscription);
        for search in &model_searches {
            subscriptions.push(cx.subscribe(
                search,
                |_this, _input, event: &console_ui::input::ComposerEvent, cx| match event {
                    console_ui::input::ComposerEvent::Edited
                    | console_ui::input::ComposerEvent::Focus => cx.notify(),
                    _ => {}
                },
            ));
        }
        subscriptions.push(cx.subscribe(
            &keybindings_search,
            |_this, _input, event: &console_ui::input::ComposerEvent, cx| match event {
                console_ui::input::ComposerEvent::Edited
                | console_ui::input::ComposerEvent::Focus => cx.notify(),
                _ => {}
            },
        ));

        let mcp = crate::settings::mcp::McpTabState::new(app.clone(), window, cx);
        let prompts = crate::settings::prompts::PromptTabState::new(app.clone(), window, cx);

        // GitHub PAT field. Created up front (like the other settings inputs)
        // so its entity identity is stable across renders — rebuilding it each
        // render would drop focus and any half-typed token on every keystroke.
        //
        // Editable on purpose: this is where the token is entered. It is
        // cleared the moment it is submitted (see on_github_submit), which is
        // what keeps the credential from lingering client-side — a read-only
        // field would block pasting entirely.
        let github_token_input =
            cx.new(|cx| ComposerInput::new(window, cx).placeholder("ghp_… or github_pat_…"));
        subscriptions.push(cx.subscribe(
            &github_token_input,
            |_this, _input, event: &console_ui::input::ComposerEvent, cx| match event {
                console_ui::input::ComposerEvent::Edited
                | console_ui::input::ComposerEvent::Focus => cx.notify(),
                _ => {}
            },
        ));

        // Speech-to-text pair fields, created up front for the same reason:
        // stable entities keep focus and half-typed values across renders.
        let stt_account_input =
            cx.new(|cx| ComposerInput::new(window, cx).placeholder("Cloudflare account ID"));
        subscriptions.push(cx.subscribe(
            &stt_account_input,
            |_this, _input, event: &console_ui::input::ComposerEvent, cx| match event {
                console_ui::input::ComposerEvent::Edited
                | console_ui::input::ComposerEvent::Focus => cx.notify(),
                _ => {}
            },
        ));
        let stt_token_input = cx.new(|cx| ComposerInput::new(window, cx).placeholder("API token"));
        subscriptions.push(cx.subscribe(
            &stt_token_input,
            |_this, _input, event: &console_ui::input::ComposerEvent, cx| match event {
                console_ui::input::ComposerEvent::Edited
                | console_ui::input::ComposerEvent::Focus => cx.notify(),
                _ => {}
            },
        ));

        // Account rename field. Created up front for the same reason as the
        // others: a stable entity keeps focus and half-typed names across
        // renders. Seeded with the account's display name when the form opens.
        let rename_input = cx.new(|cx| ComposerInput::new(window, cx).placeholder("Account name"));
        subscriptions.push(cx.subscribe(
            &rename_input,
            |_this, _input, event: &console_ui::input::ComposerEvent, cx| match event {
                console_ui::input::ComposerEvent::Edited
                | console_ui::input::ComposerEvent::Focus => cx.notify(),
                _ => {}
            },
        ));

        let server_rename_input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Name")
        });
        subscriptions.push(cx.subscribe(
            &server_rename_input,
            |this, _input, event: &console_ui::input::ComposerEvent, cx| match event {
                console_ui::input::ComposerEvent::Submit(..) => this.save_server_rename(cx),
                console_ui::input::ComposerEvent::Edited
                | console_ui::input::ComposerEvent::Focus => cx.notify(),
                _ => {}
            },
        ));
        let add_server_name_input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Uses the machine's own name if empty")
        });
        subscriptions.push(cx.subscribe(
            &add_server_name_input,
            |_this, _input, event: &console_ui::input::ComposerEvent, cx| match event {
                console_ui::input::ComposerEvent::Edited
                | console_ui::input::ComposerEvent::Focus => cx.notify(),
                _ => {}
            },
        ));

        Self {
            app,
            active_tab: initial_tab,
            focus_handle,
            github_token_input,
            stt_account_input,
            stt_token_input,
            rename_input,
            server_rename_input,
            add_server_name_input,
            server_page_open: false,
            api_key_inputs: std::collections::HashMap::new(),
            rename_form_open: false,
            stt_form_open: false,
            account_dialog_open: false,
            model_vision_input,
            model_smol_input,
            model_menus,
            model_searches,
            model_tabs: [
                console_ui::PickerTab::Favorites,
                console_ui::PickerTab::Favorites,
            ],
            keybindings_search,
            model_saving: false,
            model_error: None,
            mcp,
            prompts,
            experimental: Default::default(),
            _subscriptions: subscriptions,
        }
    }

    pub fn apply_model_settings(
        &mut self,
        settings: &console_core::ConsoleSettings,
        cx: &mut Context<Self>,
    ) {
        self.model_vision_input.update(cx, |input, cx| {
            input.set_content(
                settings
                    .model_roles
                    .as_ref()
                    .and_then(|roles| roles.vision.clone())
                    .unwrap_or_default(),
                cx,
            );
        });
        self.model_smol_input.update(cx, |input, cx| {
            input.set_content(
                settings
                    .model_roles
                    .as_ref()
                    .and_then(|roles| roles.smol.clone())
                    .unwrap_or_default(),
                cx,
            );
        });
    }

    pub fn set_tab(
        &mut self,
        tab: SettingsTab,
        server: Option<String>,
        client: console_core::ConsoleClient,
        cx: &mut Context<Self>,
    ) {
        self.active_tab = tab;
        if tab == SettingsTab::Mcp {
            self.mcp.fetch_mcp_servers_with_client(client, cx);
        } else if tab == SettingsTab::Prompts {
            self.prompts.fetch_for(server, client, cx);
        } else if tab == SettingsTab::Experimental {
            self.experimental.fetch(client, cx);
        }
        cx.notify();
    }

    pub fn active_tab(&self) -> SettingsTab {
        self.active_tab
    }

    /// The focus handle the settings hold while they own the window.
    ///
    /// The workspace is unmounted while the settings are open, so the
    /// composer that had the focus goes with it. The settings take the focus
    /// instead, or the window root would swallow every keystroke.
    pub fn settings_focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// True while a modal is open on top of the settings.
    ///
    /// The window root uses this to tell "close the modal" from "close the
    /// settings": one Escape must only close one thing.
    pub fn modal_open(&self) -> bool {
        if self.mcp.is_modal_open || self.prompts.is_modal_open {
            return true;
        }
        // Rename, speech-to-text and account dialogs keep their state on the app, so
        // their open flags are mirrored here by the observe callback:
        // reading the app entity here can panic while a listener keyed to
        // the app entity is running.
        self.rename_form_open
            || self.stt_form_open
            || self.account_dialog_open
            || self.server_page_open
    }

    fn save_server_rename(&mut self, cx: &mut Context<Self>) {
        let name = self
            .server_rename_input
            .read(cx)
            .content()
            .trim()
            .to_string();
        if name.is_empty() {
            return;
        }
        if let Some(app) = self.app.upgrade() {
            app.update(cx, |app_state, cx| {
                app_state.rename_account_server(name, cx);
            });
        }
    }

    /// Close any modal open on top of the settings.
    pub fn close_modals(&mut self, cx: &mut Context<Self>) {
        self.mcp.is_modal_open = false;
        self.prompts.is_modal_open = false;
        self.mcp.is_modal_open = false;
        // The rename dialog belongs to the app state.
        if let Some(app) = self.app.upgrade() {
            app.update(cx, |app_state, cx| {
                app_state.close_rename_form(cx);
                app_state.set_stt_form_open(false, cx);
                app_state.close_account_dialogs(cx);
                app_state.show_server_page(None, cx);
            });
        }
        cx.notify();
    }

    /// Build one row per key-taking provider, creating each row's key field on
    /// first render.
    ///
    /// The fields are lazy because the provider catalog is fetched from the
    /// server, so which providers take a key is not known when the window is
    /// built — and a field per provider (rather than one shared) keeps a key
    /// typed against one row from being submittable against another.
    fn build_api_key_sections(
        &mut self,
        app_entity: &Entity<ConsoleDesktopApp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<console_ui::settings::ApiKeyProviderSection> {
        // Snapshot what the rows need out of the app entity first, so the read
        // guard is dropped before this method creates entities via `cx`.
        let rows: Vec<(
            String,
            String,
            String,
            Option<console_core::types::ProviderCredentialStatus>,
            bool,
            bool,
            Option<String>,
        )> = {
            let app = app_entity.read(cx);
            let creds = app.provider_credentials.read(cx);
            app.settings_catalog()
                .providers
                .iter()
                .filter(|p| p.auth_method == "api-key")
                .map(|p| {
                    (
                        p.name.clone(),
                        p.display_name.clone(),
                        p.description.clone(),
                        creds.statuses.get(&p.name).cloned(),
                        creds.busy.contains(&p.name),
                        creds.forms_open.contains(&p.name),
                        creds.error.clone(),
                    )
                })
                .collect()
        };

        let mut sections = Vec::with_capacity(rows.len());
        for (provider_id, display_name, description, status, busy, form_open, error) in rows {
            let input = self
                .api_key_inputs
                .entry(provider_id.clone())
                .or_insert_with(|| cx.new(|cx| ComposerInput::new(window, cx).placeholder("sk-…")));

            let on_toggle: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                let app_handle = self.app.clone();
                let provider_id = provider_id.clone();
                Rc::new(move |_w: &mut Window, cx: &mut App| {
                    if let Some(app) = app_handle.upgrade() {
                        app.update(cx, |app_state, cx| {
                            let next = !app_state
                                .provider_credentials
                                .read(cx)
                                .forms_open
                                .contains(&provider_id);
                            app_state.set_provider_credential_form_open(
                                provider_id.clone(),
                                next,
                                cx,
                            );
                        });
                    }
                })
            };
            let on_submit: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                let app_handle = self.app.clone();
                let provider_id = provider_id.clone();
                let input = input.clone();
                Rc::new(move |key: String, _w: &mut Window, cx: &mut App| {
                    if let Some(app) = app_handle.upgrade() {
                        // Clear the field as soon as the key is handed off: it
                        // is a credential, and nothing should keep a copy
                        // client-side.
                        input.update(cx, |input, cx| input.set_content("", cx));
                        app.update(cx, |app_state, cx| {
                            app_state.set_provider_credential(provider_id.clone(), key, cx);
                            app_state.set_provider_credential_form_open(
                                provider_id.clone(),
                                false,
                                cx,
                            );
                        });
                    }
                })
            };
            let on_remove: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                let app_handle = self.app.clone();
                let provider_id = provider_id.clone();
                Rc::new(move |_w: &mut Window, cx: &mut App| {
                    if let Some(app) = app_handle.upgrade() {
                        app.update(cx, |app_state, cx| {
                            app_state.clear_provider_credential(provider_id.clone(), cx);
                        });
                    }
                })
            };

            sections.push(console_ui::settings::ApiKeyProviderSection {
                provider_id,
                display_name,
                description,
                status,
                busy,
                form_open,
                error,
                key_input: Some(input.clone()),
                on_toggle_form: on_toggle,
                on_submit,
                on_remove,
            });
        }
        sections
    }

    /// The Account tab's open dialog, if any: rename a server, add one, or the
    /// details of a synced prompt or skill.
    fn render_account_dialog(
        &self,
        app_entity: &Entity<ConsoleDesktopApp>,
        on_select_tab: &Rc<dyn Fn(SettingsTab, &mut Window, &mut App) + 'static>,
        cx: &App,
    ) -> Option<gpui::AnyElement> {
        let account = app_entity.read(cx).account.read(cx);
        let on_close: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
            let app_handle = self.app.clone();
            Rc::new(move |_w, cx| {
                if let Some(app) = app_handle.upgrade() {
                    app.update(cx, |this, cx| this.close_account_dialogs(cx));
                }
            })
        };

        if let Some(rename) = account.rename_server.as_ref() {
            let app_handle = self.app.clone();
            let input = self.server_rename_input.clone();
            return Some(
                console_ui::settings::RenameServerModal {
                    device: rename.device,
                    input: input.clone(),
                    busy: rename.busy,
                    error: rename.error.clone(),
                    on_save: Rc::new(move |_w, cx| {
                        let name = input.read(cx).content().trim().to_string();
                        if let Some(app) = app_handle.upgrade()
                            && !name.is_empty()
                        {
                            app.update(cx, |this, cx| this.rename_account_server(name, cx));
                        }
                    }),
                    on_close,
                }
                .into_any_element(),
            );
        }

        let changed = |at: i64| console_shared::time::format_time_ago(at, now_ms(), "a while ago");
        if let Some(prompt) = account.selected_prompt() {
            let total = account.prompts.as_ref().map_or(0, |p| p.servers_total);
            let open = on_select_tab.clone();
            return Some(
                SyncItemModal {
                    name: prompt.name.clone(),
                    text: prompt.content.clone(),
                    version: None,
                    changed: changed(prompt.updated_at),
                    from: prompt.updated_by.clone(),
                    servers: format!("{} of {total}", prompt.servers_synced),
                    hint: "Edits and deletes on the Prompts page reach every server.",
                    action: kit::button(
                        &Theme::current(cx),
                        "sync-open-prompts",
                        "Open in Prompts",
                        true,
                        move |w, cx| open(SettingsTab::Prompts, w, cx),
                    )
                    .into_any_element(),
                    on_close,
                }
                .into_any_element(),
            );
        }
        if let Some(skill) = account.selected_skill() {
            let app_handle = self.app.clone();
            let key = skill.key.clone();
            let name = skill.name.clone();
            return Some(
                SyncItemModal {
                    name: skill.name.clone(),
                    text: skill.description.clone(),
                    version: Some(skill.version.to_string()),
                    changed: changed(skill.updated_at),
                    from: skill.updated_by.clone(),
                    servers: format!("{} of {}", skill.servers_synced, account.skills.servers_total),
                    hint: "To change a skill, edit its file on any server.",
                    action: kit::danger_button(
                        &Theme::current(cx),
                        "skill-delete",
                        "Delete",
                        move |window, cx| {
                            let Some(app) = app_handle.upgrade() else {
                                return;
                            };
                            let key = key.clone();
                            let reply = window.prompt(
                                gpui::PromptLevel::Warning,
                                &format!("Delete {name}?"),
                                Some("It is removed from your account and from the copies on your servers. This can't be undone."),
                                &["Delete", "Cancel"],
                                cx,
                            );
                            cx.spawn(async move |cx| {
                                if reply.await.ok() == Some(0) {
                                    app.update(cx, |this, cx| this.delete_skill(key, cx));
                                }
                            })
                            .detach();
                        },
                    )
                    .into_any_element(),
                    on_close,
                }
                .into_any_element(),
            );
        }

        let add = account.add_server.as_ref()?;
        let name = self.add_server_name_input.read(cx).content().to_string();
        let command = account
            .code
            .as_ref()
            .map(|c| console_ui::settings::login_command(Some(c.code.as_str()), &name));
        let expires = account
            .code
            .as_ref()
            .map(|c| {
                let now = now_ms();
                let left = c.expires_at - now;
                if left > 0 {
                    format!(
                        "Works once and expires in {} min.",
                        (left + 59_999) / 60_000
                    )
                } else {
                    "This code has expired.".to_string()
                }
            })
            .unwrap_or_default();
        Some(
            console_ui::settings::AddServerModal {
                name_input: self.add_server_name_input.clone(),
                approval_command: console_ui::settings::login_command(None, &name),
                expires,
                copied: command.is_some() && add.copied == command,
                error: account.error.clone(),
                joined: add.joined.clone(),
                pending: pending_rows(&account.pending),
                on_copy: {
                    let app_handle = self.app.clone();
                    let command = command.clone().unwrap_or_default();
                    Rc::new(move |_w, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.clone()));
                        if let Some(app) = app_handle.upgrade() {
                            let account = app.read(cx).account.clone();
                            account.update(cx, |state, cx| {
                                if let Some(add) = state.add_server.as_mut() {
                                    add.copied = Some(command.clone());
                                }
                                cx.notify();
                            });
                        }
                    })
                },
                on_new_code: {
                    let app_handle = self.app.clone();
                    Rc::new(move |_w, cx| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |this, cx| this.create_enroll_code(cx));
                        }
                    })
                },
                command,
                on_resolve: resolve_enrollment(self.app.clone()),
                on_close,
            }
            .into_any_element(),
        )
    }

    pub fn fetch_mcp_servers(&mut self, cx: &mut Context<Self>) {
        self.mcp.fetch_mcp_servers(cx);
    }

    pub fn fetch_prompts(&mut self, cx: &mut Context<Self>) {
        let Some(app_entity) = self.app.upgrade() else {
            return;
        };
        let (server, client) = {
            let app = app_entity.read(cx);
            (app.settings_server_id(), app.client_for_selected_server())
        };
        self.prompts.fetch_for(server, client, cx);
    }

    /// Apply a prompt event from the bus to the open Prompts tab without
    /// refetching the list or showing the loading state.
    pub fn apply_prompt_event(
        &mut self,
        id: &str,
        op: &str,
        prompt: Option<Prompt>,
        cx: &mut Context<Self>,
    ) {
        if op == "deleted" {
            self.prompts.remove_prompt(id);
        } else if let Some(prompt) = prompt {
            self.prompts.apply_prompt(prompt);
        }
        cx.notify();
    }

    /// The settings server changed: drop the previous server's MCP list and
    /// read the new one's, so no edit or delete can reach a server the list
    /// does not belong to.
    pub fn reload_for_server_switch(
        &mut self,
        server: Option<String>,
        client: console_core::ConsoleClient,
        cx: &mut Context<Self>,
    ) {
        self.mcp.servers.clear();
        self.mcp.expanded_server_id = None;
        self.mcp.is_modal_open = false;
        self.prompts.prompts.clear();
        self.prompts.projects.clear();
        self.prompts.is_modal_open = false;
        self.prompts.fetch_for(server.clone(), client.clone(), cx);
        self.experimental.clear();
        if self.active_tab == SettingsTab::Experimental {
            self.experimental.fetch(client.clone(), cx);
        }
        self.mcp.fetch_mcp_servers_for(server, client, cx);
        cx.notify();
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

fn pending_rows(
    pending: &[console_core::account::PendingEnrollment],
) -> Vec<console_ui::settings::PendingRow> {
    pending
        .iter()
        .map(|p| console_ui::settings::PendingRow {
            id: p.id.clone(),
            machine_name: p.machine_name.clone(),
            detail: [p.platform.clone(), p.ip.clone()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
            check_code: p.check_code.clone(),
        })
        .collect()
}

fn resolve_enrollment(
    app: WeakEntity<ConsoleDesktopApp>,
) -> Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static> {
    Rc::new(move |id, approve, _w, cx| {
        if let Some(app) = app.upgrade() {
            app.update(cx, |this, cx| this.resolve_enrollment(id, approve, cx));
        }
    })
}

impl Focusable for SettingsWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div()
                .size_full()
                .child("Application closed")
                .into_any_element();
        };

        let active_tab = self.active_tab;

        let server_selector_element = {
            let app = app_entity.read(cx);
            let rows = app.environment_rows();
            (rows.len() > 1).then(|| {
                let theme = console_ui::Theme::current(cx);
                let selected = app.settings_server_id();
                let handle = app.settings_server_menu.clone();
                let entity = self.app.clone();
                console_ui::server_header(
                    "settings-server-selector",
                    &theme,
                    rows,
                    selected,
                    handle,
                    Rc::new(move |server_id: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| this.select_settings_server(server_id, cx));
                        }
                    }),
                )
            })
        };

        // Built before the `app` read guard below: creating each field needs
        // `&mut self`, which a live Ref would forbid. Doing it here also keeps
        // the guard from being held across the whole tab's render.
        let api_keys = if active_tab == SettingsTab::Providers {
            self.build_api_key_sections(&app_entity, window, cx)
        } else {
            Vec::new()
        };

        let app = app_entity.read(cx);
        let github = app.github.read(cx);
        let stt = app.stt.read(cx);
        let auth = app.auth.read(cx);
        let chrome = app.chrome.read(cx);
        let integrations = app.integrations.read(cx);

        let on_select_tab: Rc<dyn Fn(SettingsTab, &mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            let app_handle = self.app.clone();
            Rc::new(move |tab: SettingsTab, _w: &mut Window, cx: &mut App| {
                if tab == SettingsTab::Usage
                    && let Some(app) = app_handle.upgrade()
                {
                    app.update(cx, |app_state, cx| {
                        app_state.fetch_usage(cx);
                        // A key provider usage card reads signed-in from whether a
                        // key is stored, so the credential status has to be current
                        // here too, not only via open_settings_tab.
                        app_state.refresh_provider_credentials(cx);
                    });
                }
                if tab == SettingsTab::Account
                    && let Some(app) = app_handle.upgrade()
                {
                    app.update(cx, |app_state, cx| {
                        app_state.refresh_account(cx);
                    });
                }
                if tab == SettingsTab::Mcp {
                    entity.update(cx, |this, cx| {
                        this.fetch_mcp_servers(cx);
                    });
                }
                if tab == SettingsTab::Prompts {
                    entity.update(cx, |this, cx| {
                        this.fetch_prompts(cx);
                    });
                }
                if tab == SettingsTab::Experimental
                    && let Some(app) = app_handle.upgrade()
                {
                    let client = app.read(cx).client_for_selected_server();
                    entity.update(cx, |this, cx| this.experimental.fetch(client, cx));
                }
                if tab == SettingsTab::Browser
                    && let Some(app) = app_handle.upgrade()
                {
                    app.update(cx, |app_state, cx| {
                        app_state.fetch_chrome_profiles(cx);
                    });
                }
                // Sidebar clicks bypass set_tab, and without this the GitHub
                // row never re-reads: one failed load stuck it on
                // "Not connected" until the whole window reopened.
                if tab == SettingsTab::Providers
                    && let Some(app) = app_handle.upgrade()
                {
                    app.update(cx, |app_state, cx| {
                        app_state.refresh_github_status(cx);
                        app_state.refresh_provider_credentials(cx);
                        app_state.refresh_stt_status(cx);
                    });
                }
                if tab == SettingsTab::Integrations
                    && let Some(app) = app_handle.upgrade()
                {
                    app.update(cx, |app_state, cx| {
                        app_state.refresh_integrations(cx);
                    });
                }
                entity.update(cx, |this, cx| {
                    this.active_tab = tab;
                    if tab != SettingsTab::Mcp {
                        this.mcp.is_modal_open = false;
                    }
                    if tab != SettingsTab::Account
                        && let Some(app) = app_handle.upgrade()
                    {
                        app.update(cx, |app_state, cx| {
                            app_state.close_account_dialogs(cx);
                            app_state.show_server_page(None, cx);
                        });
                    }
                    // The rename dialog belongs to the providers tab the
                    // same way.
                    if tab != SettingsTab::Providers
                        && let Some(app) = app_handle.upgrade()
                    {
                        app.update(cx, |app_state, cx| {
                            app_state.close_rename_form(cx);
                        });
                    }
                    cx.notify();
                });
            })
        };

        // The read guard below cannot outlive the match (one arm needs
        // &mut cx), so the pairing state the modals show is copied out
        // first.

        let content = match active_tab {
            SettingsTab::Providers => {
                let on_login: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |provider: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.login_provider(provider, cx);
                            });
                        }
                    })
                };

                let on_github_toggle: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |_w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                let next = !app_state.github.read(cx).form_open;
                                app_state.set_github_form_open(next, cx);
                            });
                        }
                    })
                };
                let on_github_submit: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    let input = self.github_token_input.clone();
                    Rc::new(move |token: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            // Clear the field as soon as the token is handed
                            // off: it is a credential, and nothing should keep
                            // it on screen after submission.
                            input.update(cx, |input, cx| input.set_content("", cx));
                            app.update(cx, |app_state, cx| {
                                app_state.connect_github(token, cx);
                                app_state.set_github_form_open(false, cx);
                            });
                        }
                    })
                };
                let on_github_disconnect: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |_w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| app_state.disconnect_github(cx));
                        }
                    })
                };

                let on_stt_connect: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |provider: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.open_stt_config(provider, cx);
                            });
                        }
                    })
                };
                let on_stt_use: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |provider: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.activate_stt_provider(provider, cx);
                            });
                        }
                    })
                };
                let on_stt_disconnect: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |_w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| app_state.disconnect_stt(cx));
                        }
                    })
                };

                ProvidersPage {
                    providers: app.settings_catalog().providers.clone(),
                    auth_status: auth.status.clone(),
                    logging_in: auth.logging_in.clone(),
                    on_login,
                    account_busy: auth.account_busy.clone(),
                    recent_login_account: auth.recent_login_account.clone(),
                    on_account_use: {
                        let app_handle = self.app.clone();
                        Rc::new(
                            move |provider: String, id: String, _w: &mut Window, cx: &mut App| {
                                if let Some(app) = app_handle.upgrade() {
                                    app.update(cx, |app_state, cx| {
                                        app_state.use_account(provider, id, cx);
                                    });
                                }
                            },
                        )
                    },
                    on_account_remove: {
                        let app_handle = self.app.clone();
                        // Removing is destructive but v1 keeps it a one-click
                        // action: the server response refreshes the row and a
                        // deliberate second click on a missing id answers
                        // "Unknown account." instead of removing the wrong one.
                        Rc::new(
                            move |provider: String, id: String, _w: &mut Window, cx: &mut App| {
                                if let Some(app) = app_handle.upgrade() {
                                    app.update(cx, |app_state, cx| {
                                        app_state.remove_account(provider, id, cx);
                                    });
                                }
                            },
                        )
                    },
                    on_account_rename: {
                        let app_handle = self.app.clone();
                        let input = self.rename_input.clone();
                        Rc::new(
                            move |provider: String,
                                  id: String,
                                  current: String,
                                  _w: &mut Window,
                                  cx: &mut App| {
                                if let Some(app) = app_handle.upgrade() {
                                    input.update(cx, |input, cx| input.set_content(current, cx));
                                    app.update(cx, |app_state, cx| {
                                        app_state.open_rename_form(provider, id, cx);
                                    });
                                }
                            },
                        )
                    },
                    account_error: auth.account_error.clone(),
                    login_error: auth.login_error.clone(),
                    login_url: auth.login_url.clone(),
                    on_copy_login_url: Rc::new(|url: String, _w: &mut Window, cx: &mut App| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                    }),
                    api_keys,
                    github: Some(console_ui::settings::GitHubSection {
                        status: github.status.clone(),
                        busy: github.busy,
                        form_open: github.form_open,
                        error: github.error.clone(),
                        token_input: Some(self.github_token_input.clone()),
                        on_toggle_form: on_github_toggle,
                        on_submit: on_github_submit,
                        on_disconnect: on_github_disconnect,
                    }),
                    stt: Some(console_ui::settings::SttSection {
                        status: stt.status.clone(),
                        busy: stt.busy,
                        error: stt.error.clone(),
                        on_connect: on_stt_connect,
                        on_disconnect: on_stt_disconnect,
                        on_use: on_stt_use,
                    }),
                }
                .into_any_element()
            }
            SettingsTab::Account => {
                let account = app.account.read(cx);
                let now = now_ms();
                let server_row = |s: &console_core::account::AccountServer| {
                    console_ui::settings::AccountServerRow {
                        id: s.id.clone(),
                        name: s.name.clone(),
                        platform: s.platform.clone(),
                        live: account.live.get(&s.id).copied().unwrap_or_default(),
                        last_seen: s.last_heartbeat_at.map(|at| {
                            format!(
                                "Last seen {}",
                                console_shared::time::format_time_ago(at, now, "a while ago")
                            )
                        }),
                    }
                };
                let servers = account.servers.iter().map(server_row).collect();
                let detail = account
                    .open_server
                    .as_ref()
                    .and_then(|id| account.servers.iter().find(|s| &s.id == id))
                    .map(|s| console_ui::settings::ServerDetail {
                        row: server_row(s),
                        build: s.version.clone(),
                        internet: account.internet.get(&s.id).cloned().unwrap_or_default(),
                        remote_access: account
                            .remote_access
                            .get(&s.id)
                            .cloned()
                            .unwrap_or_default(),
                        update: account.updates.get(&s.id).cloned().unwrap_or_default(),
                    });
                let sync_summary = {
                    let count = |n: usize, word: &str| {
                        format!("{n} {word}{}", if n == 1 { "" } else { "s" })
                    };
                    let skills = count(account.skills.skills.len(), "skill");
                    match &account.prompts {
                        Some(p) => format!("{}, {skills}", count(p.prompts.len(), "prompt")),
                        None => skills,
                    }
                };
                let sync_page = account.sync_open.then(|| console_ui::settings::SyncPage {
                    prompts: account.prompts.as_ref().map(|p| {
                        p.prompts
                            .iter()
                            .map(|p| SyncRow {
                                item: SyncItem::Prompt(p.key.clone()),
                                name: p.name.clone(),
                                // One line is shown, so a long prompt is not laid out whole.
                                line: p
                                    .content
                                    .split_whitespace()
                                    .take(40)
                                    .collect::<Vec<_>>()
                                    .join(" "),
                            })
                            .collect()
                    }),
                    skills: account
                        .skills
                        .skills
                        .iter()
                        .map(|s| SyncRow {
                            item: SyncItem::Skill(s.key.clone()),
                            name: s.name.clone(),
                            line: s.description.clone(),
                        })
                        .collect(),
                    import: account.skills.import.as_ref().map(|i| {
                        let mut lines = vec![format!(
                            "{} skills were already on your servers. They are now on your account and copied to every server.",
                            i.added
                                .iter()
                                .chain(i.conflicts.iter().map(|c| &c.name))
                                .collect::<std::collections::HashSet<_>>()
                                .len()
                        )];
                        for c in &i.conflicts {
                            lines.push(format!("{} was different on two servers. Kept the newest, from {}.", c.name, c.from));
                        }
                        lines
                    }),
                });
                let on_open: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |id, _w, cx| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |this, cx| this.show_server_page(Some(id), cx));
                        }
                    })
                };
                let on_back: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |_w, cx| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |this, cx| this.show_server_page(None, cx));
                        }
                    })
                };
                let on_update: Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |id, apply, _w, cx| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |this, cx| this.update_account_server(id, apply, cx));
                        }
                    })
                };
                let app_handle = self.app.clone();
                let on_refresh: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = app_handle.clone();
                    Rc::new(move |_w, cx| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |this, cx| this.refresh_account_forced(cx));
                        }
                    })
                };
                let on_remove: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = app_handle.clone();
                    Rc::new(move |id, window, cx| {
                        let Some(app) = app_handle.upgrade() else {
                            return;
                        };
                        let name = app
                            .read(cx)
                            .account
                            .read(cx)
                            .servers
                            .iter()
                            .find(|s| s.id == id)
                            .map(|s| s.name.clone())
                            .unwrap_or_else(|| "this server".to_string());
                        let reply = window.prompt(
                            gpui::PromptLevel::Warning,
                            &format!("Remove {name}?"),
                            Some("It stops accepting this account. Run console login on it to add it again."),
                            &["Remove", "Cancel"],
                            cx,
                        );
                        cx.spawn(async move |cx| {
                            if reply.await.ok() == Some(0) {
                                app.update(cx, |this, cx| this.revoke_account_server(id, cx));
                            }
                        })
                        .detach();
                    })
                };
                let on_add_server: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = app_handle.clone();
                    let input = self.add_server_name_input.clone();
                    Rc::new(move |window, cx| {
                        if let Some(app) = app_handle.upgrade() {
                            input.update(cx, |input, cx| input.set_content("", cx));
                            app.update(cx, |this, cx| this.open_add_server(cx));
                            let focus = input.read(cx).focus();
                            window.on_next_frame(move |window, cx| window.focus(&focus, cx));
                        }
                    })
                };
                let on_rename: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = app_handle.clone();
                    let input = self.server_rename_input.clone();
                    Rc::new(move |id, window, cx| {
                        let Some(app) = app_handle.upgrade() else {
                            return;
                        };
                        let name = app
                            .read(cx)
                            .account
                            .read(cx)
                            .servers
                            .iter()
                            .find(|s| s.id == id)
                            .map(|s| s.name.clone())
                            .unwrap_or_default();
                        input.update(cx, |input, cx| input.set_content(name, cx));
                        app.update(cx, |this, cx| this.open_server_rename(id, false, cx));
                        let focus = input.read(cx).focus();
                        window.on_next_frame(move |window, cx| window.focus(&focus, cx));
                    })
                };
                let on_rename_device: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = app_handle.clone();
                    let input = self.server_rename_input.clone();
                    Rc::new(move |id, window, cx| {
                        let Some(app) = app_handle.upgrade() else {
                            return;
                        };
                        let name = app
                            .read(cx)
                            .account
                            .read(cx)
                            .devices
                            .iter()
                            .find(|d| d.id == id)
                            .map(|d| d.name.clone())
                            .unwrap_or_default();
                        input.update(cx, |input, cx| input.set_content(name, cx));
                        app.update(cx, |this, cx| this.open_server_rename(id, true, cx));
                        let focus = input.read(cx).focus();
                        window.on_next_frame(move |window, cx| window.focus(&focus, cx));
                    })
                };
                let on_sign_out: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = app_handle;
                    Rc::new(move |window, cx| {
                        let Some(app) = app_handle.upgrade() else {
                            return;
                        };
                        let reply = window.prompt(
                            gpui::PromptLevel::Warning,
                            "Sign out?",
                            Some("This device forgets your account and its servers."),
                            &["Sign out", "Cancel"],
                            cx,
                        );
                        cx.spawn(async move |cx| {
                            if reply.await.ok() == Some(0) {
                                app.update(cx, |this, cx| this.sign_out_account(cx));
                            }
                        })
                        .detach();
                    })
                };
                console_ui::settings::AccountPage {
                    name: account
                        .session
                        .as_ref()
                        .map(|s| s.profile.display_name.clone())
                        .unwrap_or_default(),
                    email: account
                        .session
                        .as_ref()
                        .map(|s| s.profile.email.clone())
                        .unwrap_or_default(),
                    pending: pending_rows(&account.pending),
                    servers,
                    detail,
                    sync_page,
                    sync_summary,
                    on_sync: {
                        let app_handle = self.app.clone();
                        Rc::new(move |_w, cx| {
                            if let Some(app) = app_handle.upgrade() {
                                app.update(cx, |this, cx| this.show_sync_page(true, cx));
                            }
                        })
                    },
                    on_sync_back: {
                        let app_handle = self.app.clone();
                        Rc::new(move |_w, cx| {
                            if let Some(app) = app_handle.upgrade() {
                                app.update(cx, |this, cx| this.show_sync_page(false, cx));
                            }
                        })
                    },
                    on_sync_select: {
                        let app_handle = self.app.clone();
                        Rc::new(move |item, _w, cx| {
                            if let Some(app) = app_handle.upgrade() {
                                app.update(cx, |this, cx| this.select_sync_item(item, cx));
                            }
                        })
                    },
                    on_skill_import_done: {
                        let app_handle = self.app.clone();
                        Rc::new(move |_w, cx| {
                            if let Some(app) = app_handle.upgrade() {
                                app.update(cx, |this, cx| this.dismiss_skill_import(cx));
                            }
                        })
                    },
                    on_open,
                    on_back,
                    on_update,
                    on_internet: {
                        let app_handle = self.app.clone();
                        Rc::new(move |id, action, _w, cx| {
                            if let Some(app) = app_handle.upgrade() {
                                app.update(cx, |this, cx| {
                                    this.account_internet(id, Some(action), cx)
                                });
                            }
                        })
                    },
                    on_remote_access: {
                        let app_handle = self.app.clone();
                        Rc::new(move |id, allow, _w, cx| {
                            if let Some(app) = app_handle.upgrade() {
                                app.update(cx, |this, cx| {
                                    this.account_remote_access(id, Some(allow), cx)
                                });
                            }
                        })
                    },
                    devices: account
                        .devices
                        .iter()
                        .map(|d| console_ui::settings::DeviceRow {
                            id: d.id.clone(),
                            name: d.name.clone(),
                            platform: d.platform.clone(),
                            last_used: format!(
                                "Last used {}",
                                console_shared::time::format_time_ago(
                                    d.last_used_at,
                                    now,
                                    "a while ago"
                                )
                            ),
                            current: d.current,
                        })
                        .collect(),
                    loading: account.loading && account.loading_shown,
                    error: account.error.clone(),
                    on_refresh,
                    on_resolve: resolve_enrollment(self.app.clone()),
                    on_add_server,
                    on_rename,
                    on_remove,
                    on_rename_device,
                    on_revoke_device: {
                        let app_handle = self.app.clone();
                        Rc::new(move |id: String, window, cx| {
                            let Some(app) = app_handle.upgrade() else {
                                return;
                            };
                            let name = app
                                .read(cx)
                                .account
                                .read(cx)
                                .devices
                                .iter()
                                .find(|d| d.id == id)
                                .map(|d| d.name.clone())
                                .unwrap_or_else(|| "this device".to_string());
                            let reply = window.prompt(
                                gpui::PromptLevel::Warning,
                                &format!("Sign out {name}?"),
                                Some("It will be signed out of your account."),
                                &["Sign out", "Cancel"],
                                cx,
                            );
                            cx.spawn(async move |cx| {
                                if reply.await.ok() == Some(0) {
                                    app.update(cx, |this, cx| this.revoke_device(id, cx));
                                }
                            })
                            .detach();
                        })
                    },
                    on_revoke_others: {
                        let app_handle = self.app.clone();
                        Rc::new(move |window, cx| {
                            let Some(app) = app_handle.upgrade() else {
                                return;
                            };
                            let reply = window.prompt(
                                gpui::PromptLevel::Warning,
                                "Sign out other devices?",
                                Some("Every other signed-in device is signed out."),
                                &["Sign out others", "Cancel"],
                                cx,
                            );
                            cx.spawn(async move |cx| {
                                if reply.await.ok() == Some(0) {
                                    app.update(cx, |this, cx| this.revoke_other_devices(cx));
                                }
                            })
                            .detach();
                        })
                    },
                    on_sign_out,
                }
                .into_any_element()
            }
            SettingsTab::Models => {
                let do_save = {
                    let app_handle = self.app.clone();
                    let vision_input = self.model_vision_input.clone();
                    let smol_input = self.model_smol_input.clone();
                    Rc::new(move |cx: &mut App| {
                        let Some(app) = app_handle.upgrade() else {
                            return;
                        };
                        let settings = console_core::ConsoleSettings {
                            model_roles: Some(console_core::ModelRoleMapping {
                                vision: Some(vision_input.read(cx).content().trim().to_string())
                                    .filter(|v| !v.is_empty()),
                                smol: Some(smol_input.read(cx).content().trim().to_string())
                                    .filter(|v| !v.is_empty()),
                            }),
                        };
                        app.update(cx, |app_state, cx| {
                            app_state.save_model_settings(settings, cx)
                        });
                    })
                };
                let do_save_on_clear = do_save.clone();
                let on_select: Rc<
                    dyn Fn(String, String, String, Entity<ComposerInput>, &mut Window, &mut App)
                        + 'static,
                > = Rc::new(move |_role, provider, model, input, _window, cx| {
                    input.update(cx, |input, cx| {
                        input.set_content(format!("{provider}/{model}"), cx)
                    });
                    do_save(cx);
                });
                let on_clear: Rc<dyn Fn(Entity<ComposerInput>, &mut Window, &mut App) + 'static> =
                    Rc::new(move |input, _window, cx| {
                        input.update(cx, |input, cx| {
                            input.clear(cx);
                        });
                        do_save_on_clear(cx);
                    });
                let self_entity = cx.entity().downgrade();
                let app_for_tab = self.app.clone();
                let on_tab: Rc<
                    dyn Fn(usize, console_ui::PickerTab, &mut Window, &mut App) + 'static,
                > = Rc::new(move |idx, tab, _window, cx| {
                    if let Some(settings) = self_entity.upgrade() {
                        settings.update(cx, |this, cx| {
                            if idx < 2 {
                                this.model_tabs[idx] = tab.clone();
                                cx.notify();
                            }
                        });
                    }
                    // Fetch the tab's live models the way the composer and
                    // mobile pickers do. A provider with no static catalog
                    // list (opencode) otherwise stays empty when the startup
                    // pre-warm missed it. Idempotent and safe on error.
                    if let console_ui::PickerTab::Provider(provider) = &tab
                        && let Some(app) = app_for_tab.upgrade()
                    {
                        app.update(cx, |app_state, cx| {
                            if let Some(server_id) = app_state.settings_server_id() {
                                app_state.load_models_for_provider(&server_id, provider, cx);
                            }
                        });
                    }
                });
                let app_for_fav = self.app.clone();
                let on_favorite: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static> =
                    Rc::new(move |provider, model_id, _window, cx| {
                        if let Some(app) = app_for_fav.upgrade() {
                            app.update(cx, |app_state, cx| {
                                let server_id = app_state.settings_server_id();
                                app_state.toggle_model_favorite(server_id, provider, model_id, cx);
                            });
                        }
                    });
                ModelsPage {
                    providers: app.settings_catalog().offered.clone(),
                    models_by_provider: app.settings_catalog().models.clone(),
                    tabs: self.model_tabs.clone(),
                    favorites: app.settings_catalog().favorites.clone(),
                    vision_input: self.model_vision_input.clone(),
                    smol_input: self.model_smol_input.clone(),
                    menus: self.model_menus.clone(),
                    searches: self.model_searches.clone(),
                    on_select,
                    on_clear,
                    on_tab,
                    on_favorite,
                    saving: self.model_saving,
                    error: self.model_error.clone(),
                }
                .into_any_element()
            }
            SettingsTab::Integrations => {
                let on_refresh: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |_w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.refresh_integrations(cx);
                            });
                        }
                    })
                };
                let on_install: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |id: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.install_integration(&id, cx);
                            });
                        }
                    })
                };
                let on_update: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |id: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.update_integration(&id, cx);
                            });
                        }
                    })
                };
                IntegrationsPage {
                    integrations: integrations.rows.clone(),
                    loading: integrations.loading,
                    error: integrations.error.clone(),
                    on_refresh,
                    on_install,
                    on_update,
                }
                .into_any_element()
            }
            SettingsTab::Usage => {
                let on_refresh: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |_w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                if app_state.usage_show_stats {
                                    app_state.fetch_usage_stats(cx);
                                } else {
                                    app_state.fetch_usage(cx);
                                }
                            });
                        }
                    })
                };

                let on_login: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |provider: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.login_provider(provider, cx);
                            });
                        }
                    })
                };

                UsagePage {
                    reports: app.usage_reports.clone(),
                    providers: app.settings_catalog().providers.clone(),
                    auth_status: auth.status.clone(),
                    credentials: std::rc::Rc::new(
                        app.provider_credentials.read(cx).statuses.clone(),
                    ),
                    loading: app.usage_loading,
                    show_stats: app.usage_show_stats,
                    stats: app.usage_stats.clone(),
                    stats_days: app.usage_stats_days,
                    stats_loading: app.usage_stats_loading,
                    on_view: {
                        let app_handle = self.app.clone();
                        Rc::new(move |show: bool, _w: &mut Window, cx: &mut App| {
                            if let Some(app) = app_handle.upgrade() {
                                app.update(cx, |app_state, cx| app_state.set_usage_view(show, cx));
                            }
                        })
                    },
                    on_days: {
                        let app_handle = self.app.clone();
                        Rc::new(move |days: i32, _w: &mut Window, cx: &mut App| {
                            if let Some(app) = app_handle.upgrade() {
                                app.update(cx, |app_state, cx| {
                                    app_state.set_usage_stats_days(days, cx)
                                });
                            }
                        })
                    },
                    on_refresh,
                    on_login,
                }
                .into_any_element()
            }
            SettingsTab::Projects => {
                let on_add_project: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |window: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                // The palette belongs to the workspace, so the
                                // settings step aside for it.
                                app_state.open_project_browse(window, cx);
                            });
                        }
                    })
                };

                let on_remove_project: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |proj_id: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.remove_project(proj_id, cx);
                            });
                        }
                    })
                };

                ProjectsPage {
                    projects: app.projects_of_settings_server(),
                    on_add_project,
                    on_remove_project,
                }
                .into_any_element()
            }
            SettingsTab::Mcp => self.mcp.render_mcp_tab(window, cx),
            SettingsTab::Prompts => self.prompts.render_tab(window, cx),
            SettingsTab::Experimental => self.experimental.render_tab(cx),
            SettingsTab::DeletedChats => {
                let on_restore: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |session_id: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.restore_deleted_session(session_id, cx);
                            });
                        }
                    })
                };

                let on_permanent_delete: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |session_id: String, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.permanent_delete_session(session_id, cx);
                            });
                        }
                    })
                };

                let on_restore_all: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |_w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.restore_all_deleted_sessions(cx);
                            });
                        }
                    })
                };

                let on_delete_all: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(move |window: &mut Window, cx: &mut App| {
                        let Some(app) = app_handle.upgrade() else {
                            return;
                        };
                        let reply = window.prompt(
                            gpui::PromptLevel::Warning,
                            "Delete every chat in the trash?",
                            Some("They are deleted permanently and can't be restored."),
                            &["Delete all", "Cancel"],
                            cx,
                        );
                        cx.spawn(async move |cx| {
                            if reply.await.ok() == Some(0) {
                                app.update(cx, |this, cx| this.permanent_delete_all_sessions(cx));
                            }
                        })
                        .detach();
                    })
                };

                let on_open_moved: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
                    let app_handle = self.app.clone();
                    Rc::new(
                        move |session_id: String, window: &mut Window, cx: &mut App| {
                            if let Some(app) = app_handle.upgrade() {
                                app.update(cx, |app_state, cx| {
                                    app_state.open_moved_deleted_chat(&session_id, window, cx);
                                });
                            }
                        },
                    )
                };

                DeletedChatsPage {
                    deleted_sessions: app.deleted_sessions.clone(),
                    moved_to: app.moved_deleted_chats(),
                    on_open_moved,
                    on_restore,
                    on_permanent_delete,
                    busy: app.emptying_trash,
                    error: app.trash_error.clone(),
                    on_restore_all,
                    on_delete_all,
                }
                .into_any_element()
            }
            SettingsTab::Keybindings => KeybindingsPage {
                filter_query: self.keybindings_search.read(cx).content().to_string(),
                search_input: Some(self.keybindings_search.clone()),
            }
            .into_any_element(),
            SettingsTab::Updates => {
                let app_handle = self.app.clone();
                let on_check: Rc<dyn Fn(&mut Window, &mut App) + 'static> =
                    Rc::new(move |_w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| app_state.check_for_update(cx));
                        }
                    });
                let app_handle = self.app.clone();
                let on_install: Rc<dyn Fn(&mut Window, &mut App) + 'static> =
                    Rc::new(move |_w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| app_state.install_update(cx));
                        }
                    });
                UpdatesPage {
                    installed_build: crate::state::updates::installed_build(),
                    status: app.update.read(cx).status.clone(),
                    on_check,
                    on_install,
                }
                .into_any_element()
            }
            SettingsTab::Browser => {
                let app_handle = self.app.clone();
                let on_refresh: Rc<dyn Fn(&mut Window, &mut App) + 'static> =
                    Rc::new(move |_w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.fetch_chrome_profiles(cx);
                            });
                        }
                    });
                let app_handle = self.app.clone();
                let on_select: Rc<dyn Fn(usize, &mut Window, &mut App) + 'static> =
                    Rc::new(move |index, _w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.select_chrome_profile(index, cx);
                            });
                        }
                    });
                let app_handle = self.app.clone();
                let on_import: Rc<dyn Fn(&mut Window, &mut App) + 'static> =
                    Rc::new(move |_w: &mut Window, cx: &mut App| {
                        if let Some(app) = app_handle.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.import_chrome_profile(cx);
                            });
                        }
                    });

                BrowserPage {
                    profiles: chrome
                        .profiles
                        .iter()
                        .map(|p| BrowserProfileRow {
                            id: p.id.clone(),
                            name: p.name.clone(),
                        })
                        .collect(),
                    selected_profile: chrome.selected_profile,
                    loading_profiles: chrome.profiles_loading,
                    importing: chrome.importing,
                    status: chrome.status.clone(),
                    history_count: console_ui::browser::browser_state::history_len(),
                    on_refresh_profiles: on_refresh,
                    on_select_profile: on_select,
                    on_import,
                }
                .into_any_element()
            }
        };

        // The modals. They are built here rather than inside the tab so
        // they can sit above the whole window.
        let show_mcp_modal = active_tab == SettingsTab::Mcp && self.mcp.is_modal_open;
        let mcp_modal = self.mcp.render_mcp_modal(window, cx);
        let show_prompt_modal = active_tab == SettingsTab::Prompts && self.prompts.is_modal_open;
        let prompt_modal = self.prompts.render_modal(window, cx);

        // The account rename dialog: same shared shell. Its state lives on
        // the app, and it must be snapshotted here because the MCP tab's
        // `&mut cx` calls above conflict with holding the app's read guard
        // across the build. Busy and error piggyback on the account-mutation
        // state that rename_account writes.
        let (rename_target, rename_busy_src, rename_error_src) = self
            .app
            .upgrade()
            .map(|app| {
                let app = app.read(cx);
                (
                    app.auth.read(cx).rename_form.clone(),
                    app.auth.read(cx).account_busy.clone(),
                    app.auth.read(cx).account_error.clone(),
                )
            })
            .unwrap_or_default();
        let show_rename_modal = rename_target.is_some();
        let rename_busy = show_rename_modal && rename_busy_src.as_ref() == rename_target.as_ref();
        let rename_error = match rename_target.as_ref() {
            Some((rp, ri)) => rename_error_src
                .iter()
                .filter(|(p, i)| p == rp && i == ri)
                .map(|(_, text)| text.clone())
                .next(),
            None => None,
        };
        let rename_modal = console_ui::settings::RenameAccountModal {
            input: Some(self.rename_input.clone()),
            busy: rename_busy,
            error: rename_error,
            on_close: {
                let app_handle = self.app.clone();
                Rc::new(move |_w: &mut Window, cx: &mut App| {
                    if let Some(app) = app_handle.upgrade() {
                        app.update(cx, |app_state, cx| {
                            app_state.close_rename_form(cx);
                        });
                    }
                })
            },
            on_save: {
                let app_handle = self.app.clone();
                let input = self.rename_input.clone();
                Rc::new(move |_w: &mut Window, cx: &mut App| {
                    if let Some(app) = app_handle.upgrade() {
                        let name = input.read(cx).content().trim().to_string();
                        if name.is_empty() {
                            return;
                        }
                        app.update(cx, |app_state, cx| {
                            // With nothing to apply (the dialog closed under us)
                            // the field is just put away.
                            if let Some((provider, id)) =
                                app_state.auth.read(cx).rename_form.clone()
                            {
                                app_state.rename_account(provider, id, name, cx);
                            }
                        });
                        input.update(cx, |input, cx| input.set_content("", cx));
                    }
                })
            },
        };

        // The speech-to-text Connect dialog: same shell, same snapshot
        // discipline as rename.
        let (stt_busy, stt_error, stt_open, stt_provider) = self
            .app
            .upgrade()
            .map(|app| {
                let app = app.read(cx);
                (
                    app.stt.read(cx).busy,
                    app.stt.read(cx).error.clone(),
                    app.stt.read(cx).form_open,
                    app.stt.read(cx).provider.clone(),
                )
            })
            .unwrap_or((false, None, false, "cloudflare".to_string()));
        let show_stt_modal = active_tab == SettingsTab::Providers && stt_open;
        let stt_modal = console_ui::settings::SttConfigModal {
            provider: stt_provider,
            on_provider: {
                let app_handle = self.app.clone();
                Rc::new(move |provider: String, _w: &mut Window, cx: &mut App| {
                    if let Some(app) = app_handle.upgrade() {
                        app.update(cx, |app_state, cx| {
                            app_state.set_stt_provider(provider, cx);
                        });
                    }
                })
            },
            account_input: Some(self.stt_account_input.clone()),
            key_input: Some(self.stt_token_input.clone()),
            busy: stt_busy,
            error: stt_error,
            on_close: {
                let app_handle = self.app.clone();
                Rc::new(move |_w: &mut Window, cx: &mut App| {
                    if let Some(app) = app_handle.upgrade() {
                        app.update(cx, |app_state, cx| {
                            app_state.set_stt_form_open(false, cx);
                        });
                    }
                })
            },
            on_save: {
                let app_handle = self.app.clone();
                let account_input = self.stt_account_input.clone();
                let key_input = self.stt_token_input.clone();
                Rc::new(move |_w: &mut Window, cx: &mut App| {
                    if let Some(app) = app_handle.upgrade() {
                        let provider = app.read(cx).stt.read(cx).provider.clone();
                        let account_id = account_input.read(cx).content().trim().to_string();
                        let key = key_input.read(cx).content().trim().to_string();
                        if key.is_empty() || (provider == "cloudflare" && account_id.is_empty()) {
                            return;
                        }
                        // Clear the fields as soon as the key is handed off:
                        // it is a credential, and nothing should keep a copy
                        // client-side.
                        account_input.update(cx, |input, cx| input.set_content("", cx));
                        key_input.update(cx, |input, cx| input.set_content("", cx));
                        app.update(cx, |app_state, cx| {
                            app_state.save_stt_config(provider, account_id, key, cx);
                            app_state.set_stt_form_open(false, cx);
                        });
                    }
                })
            },
        };

        let account_dialog = (active_tab == SettingsTab::Account)
            .then(|| self.render_account_dialog(&app_entity, &on_select_tab, cx))
            .flatten();

        div()
            .size_full()
            // The modals are positioned against this box, so they cover
            // the whole window.
            .relative()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if event.keystroke.key == "escape" {
                    // The speech-to-text dialog's open flag is mirrored
                    // onto this window by the observe callbacks above, so
                    // it is checked first the same way as rename.
                    if this.stt_form_open {
                        if let Some(app) = this.app.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.set_stt_form_open(false, cx);
                            });
                        }
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if this.account_dialog_open {
                        if let Some(app) = this.app.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.close_account_dialogs(cx);
                            });
                        }
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if this.server_page_open {
                        if let Some(app) = this.app.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.show_server_page(None, cx);
                            });
                        }
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    // The rename dialog's open flag is mirrored the same
                    // way.
                    if this.rename_form_open {
                        if let Some(app) = this.app.upgrade() {
                            app.update(cx, |app_state, cx| {
                                app_state.close_rename_form(cx);
                            });
                        }
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    // A modal on top of the settings closes first, and the
                    // event stops there: one Escape must not close the modal
                    // *and* the settings behind it.
                    if this.mcp.is_modal_open || this.prompts.is_modal_open {
                        this.mcp.is_modal_open = false;
                        this.prompts.is_modal_open = false;
                        cx.stop_propagation();
                        cx.notify();
                    }
                    // Otherwise the event is left to bubble: the window root
                    // closes the settings and gives the workspace back.
                }
            }))
            .child(
                SettingsShell::new(active_tab, on_select_tab, content)
                    .server_selector(server_selector_element),
            )
            // The modals sit above the whole window, not inside the
            // scrolling content, so they read as dialogs.
            .when(show_mcp_modal, |el| el.child(mcp_modal))
            .when(show_prompt_modal, |el| el.child(prompt_modal))
            .when(show_rename_modal, |el| el.child(rename_modal))
            .when(show_stt_modal, |el| el.child(stt_modal))
            .children(account_dialog)
            .into_any_element()
    }
}
