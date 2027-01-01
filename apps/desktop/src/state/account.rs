//! The Console account on this desktop: sign-in, the server list, and the
//! short-lived tokens servers accept.
//!
//! Everything here talks to the control plane directly, so none of it needs a
//! server to be reachable first. A signed-in account brings its servers with
//! it; there is no separate pairing step for them.

use super::ConsoleDesktopApp;
use console_core::account::{
    self, AccountApi, AccountDevice, AccountPrompt, AccountPrompts, AccountServer, AccountSession,
    AccountSkill, AccountSkills, EnrollCode, PendingEnrollment, ServerAddress,
};
use console_ui::input::ComposerInput;
use console_ui::settings::SyncItem;
use gpui::{AppContext, Context, Entity, Window};
use std::collections::{HashMap, HashSet};

/// Refresh a server's token this long before it ends.
const TOKEN_MARGIN_MS: i64 = 60_000;

/// How often a server on the web route is checked for iroh answering again.
const ROUTE_RECHECK: std::time::Duration = std::time::Duration::from_secs(60);

/// How often the open Add server dialog looks for new machines.
const ADD_SERVER_POLL: std::time::Duration = std::time::Duration::from_secs(4);

/// The open Add server dialog. Dropping it stops the checks for new machines.
pub struct AddServer {
    /// Servers already on the account when the dialog opened.
    known: Option<HashSet<String>>,
    /// Names of the servers that joined since.
    pub joined: Vec<String>,
    /// The command last copied, so Copy reads "Copied" until it changes.
    pub copied: Option<String>,
    _watch: gpui::Task<()>,
}

/// The open Rename server dialog.
pub struct ServerRename {
    pub id: String,
    /// A signed-in device rather than a server.
    pub device: bool,
    pub busy: bool,
    pub error: Option<String>,
}

/// What the Account page and the login screen show. Its own entity, so a
/// control plane reply repaints those screens, not the whole app.
#[derive(Default)]
pub struct AccountState {
    pub session: Option<AccountSession>,
    pub servers: Vec<AccountServer>,
    /// Startup-only view: ids and addresses, fetched by the minimal endpoint.
    pub startup_servers: Vec<ServerAddress>,
    pub devices: Vec<AccountDevice>,
    pub pending: Vec<PendingEnrollment>,
    pub live: HashMap<String, console_ui::settings::ServerLive>,
    pub code: Option<EnrollCode>,
    pub add_server: Option<AddServer>,
    pub rename_server: Option<ServerRename>,
    /// The server whose page is showing.
    pub open_server: Option<String>,
    pub skills: AccountSkills,
    /// None until the control plane has answered; an older one never does.
    pub prompts: Option<AccountPrompts>,
    /// The Sync page is showing; the item is the one whose details are open.
    pub sync_open: bool,
    pub sync_selected: Option<SyncItem>,
    pub updates: HashMap<String, console_ui::settings::ServerUpdateState>,
    pub internet: HashMap<String, console_ui::settings::InternetSettings>,
    pub remote_access: HashMap<String, console_ui::settings::RemoteAccess>,
    pub busy: bool,
    pub loading: bool,
    /// The running load was asked for, so the page says it is refreshing.
    pub loading_shown: bool,
    /// When the server list was last loaded, so opening the page again shows
    /// what is already known instead of checking every server again.
    pub refreshed_at: Option<std::time::Instant>,
    pub error: Option<String>,
    /// Login screen: creating an account rather than signing in.
    pub creating: bool,
    pub password_visible: bool,
}

impl AccountState {
    pub fn selected_prompt(&self) -> Option<&AccountPrompt> {
        let Some(SyncItem::Prompt(key)) = &self.sync_selected else {
            return None;
        };
        self.prompts
            .as_ref()?
            .prompts
            .iter()
            .find(|p| &p.key == key)
    }

    pub fn selected_skill(&self) -> Option<&AccountSkill> {
        let Some(SyncItem::Skill(key)) = &self.sync_selected else {
            return None;
        };
        self.skills.skills.iter().find(|s| &s.key == key)
    }
}

/// The login form's fields.
pub struct LoginInputs {
    pub name: Entity<ComposerInput>,
    pub email: Entity<ComposerInput>,
    pub password: Entity<ComposerInput>,
}

impl LoginInputs {
    pub fn new(window: &mut Window, cx: &mut Context<ConsoleDesktopApp>) -> Self {
        let field = |placeholder: &'static str,
                     masked: bool,
                     cx: &mut Context<ConsoleDesktopApp>,
                     window: &mut Window| {
            cx.new(|cx| {
                ComposerInput::new(window, cx)
                    .search_field()
                    .masked(masked)
                    .placeholder(placeholder)
            })
        };
        Self {
            name: field("How should we call you?", false, cx, window),
            email: field("you@example.com", false, cx, window),
            password: field("Your password", true, cx, window),
        }
    }
}

/// Tokens already fetched, by server id, with when each ends.
fn token_cache() -> &'static std::sync::Mutex<HashMap<String, (String, i64)>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<String, (String, i64)>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Completed once the minimal startup fetch has settled (success, failure, or
/// sign-out), so first loads can wait for it instead of racing ahead with no
/// token. Mirrors the Android first-load gate.
fn startup_ready() -> &'static tokio::sync::Notify {
    static READY: std::sync::OnceLock<tokio::sync::Notify> = std::sync::OnceLock::new();
    READY.get_or_init(tokio::sync::Notify::new)
}

fn startup_is_ready_value() -> &'static std::sync::atomic::AtomicBool {
    static READY: std::sync::OnceLock<std::sync::atomic::AtomicBool> = std::sync::OnceLock::new();
    READY.get_or_init(|| std::sync::atomic::AtomicBool::new(false))
}

async fn mark_startup_ready() {
    if !startup_is_ready_value().swap(true, std::sync::atomic::Ordering::SeqCst) {
        startup_ready().notify_waiters();
    }
}

pub fn startup_is_ready() -> bool {
    startup_is_ready_value().load(std::sync::atomic::Ordering::SeqCst)
}

/// Wait for the minimal startup fetch, bounded so an unreachable control plane
/// cannot hold the first loads hostage.
pub async fn await_startup_ready() {
    if startup_is_ready_value().load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let _ = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        loop {
            if startup_is_ready_value().load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            startup_ready().notified().await;
        }
    })
    .await;
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

type MintLock = tokio::sync::Mutex<Option<std::time::Instant>>;

/// Held while a server's token is being minted, so the many requests of a
/// start or a reconnect share one mint instead of each asking for its own.
/// Holds when the last mint failed, so those waiting on it do not each sit
/// through a timeout of their own.
fn mint_lock(server_id: &str) -> std::sync::Arc<MintLock> {
    type Locks = std::sync::Mutex<HashMap<String, std::sync::Arc<MintLock>>>;
    static LOCKS: std::sync::OnceLock<Locks> = std::sync::OnceLock::new();
    LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .entry(server_id.to_string())
        .or_default()
        .clone()
}

/// The token for an account server, fetched when missing or about to end.
/// Account tokens end after 15 minutes, so this runs before every start of a
/// request, and the connection is rebuilt only when the token changed. The
/// minted token is also persisted under `url` when given, so a warm start can
/// reuse it without a control-plane round trip.
pub async fn fresh_server_token_for_url(
    session: &AccountSession,
    server_id: &str,
    url: Option<&str>,
) -> Option<String> {
    let lock = mint_lock(server_id);
    let asked_at = std::time::Instant::now();
    let mut failed_at = lock.lock().await;
    if let Some((token, ends)) = token_cache().lock().ok()?.get(server_id).cloned()
        && ends - now_ms() > TOKEN_MARGIN_MS
    {
        return Some(token);
    }
    // A token persisted by a recent run is still good; reuse beats a mint.
    if let Some(url) = url {
        let directory = crate::persistence::store::storage_directory();
        if let Some(token) = console_core::utils::server_auth_store::valid_token_for(
            &directory,
            url,
            now_ms() + TOKEN_MARGIN_MS,
        ) {
            return Some(token);
        }
    }
    if failed_at.is_some_and(|at| at >= asked_at) {
        return None;
    }
    let minted = AccountApi::default()
        .server_token(&session.token, server_id)
        .await;
    let Ok((token, ends)) = minted else {
        *failed_at = Some(std::time::Instant::now());
        return None;
    };
    token_cache()
        .lock()
        .ok()?
        .insert(server_id.to_string(), (token.clone(), ends));
    if let Some(url) = url {
        let directory = crate::persistence::store::storage_directory();
        if let Err(error) = console_core::utils::server_auth_store::save_account_token(
            &directory, url, &token, ends,
        ) {
            log::warn!("Could not save a server token: {error}");
        }
    }
    Some(token)
}

/// The cached token for an account server's connection, by its connection id.
/// A connection rebuilt for any reason must keep this token rather than fall
/// back to none.
pub fn cached_token_for_env(env_id: &str) -> Option<String> {
    let server_id = env_id.strip_prefix("acct-")?;
    let (token, ends) = token_cache().lock().ok()?.get(server_id).cloned()?;
    (ends > now_ms()).then_some(token)
}

/// The account token for a connection, fetching one when the cached token is
/// missing or spent. A warm start rebuilds connections before the account
/// refresh has run, so without this the first requests go out with no token
/// and the session list reads unauthenticated until the Account page is opened.
pub async fn token_for_env(env_id: &str, url: &str) -> Option<String> {
    // Only an account server has another source to turn to, so any other keeps
    // its stored credential whatever its recorded end.
    let Some(server_id) = env_id.strip_prefix("acct-") else {
        return crate::persistence::server_auth_token(url);
    };
    if let Some(token) = cached_token_for_env(env_id) {
        return Some(token);
    }
    // A persisted token from a recent run: no control plane needed at all.
    let directory = crate::persistence::store::storage_directory();
    if let Some(token) = console_core::utils::server_auth_store::valid_token_for(
        &directory,
        url,
        now_ms() + TOKEN_MARGIN_MS,
    ) {
        return Some(token);
    }
    let session = account::load_session(&directory)?;
    // The startup fetch carries every server's token from a control plane
    // that supports it, so a mint now would be a wasted round trip.
    if !startup_is_ready() {
        await_startup_ready().await;
        if let Some(token) = cached_token_for_env(env_id) {
            return Some(token);
        }
    }
    fresh_server_token_for_url(&session, server_id, Some(url)).await
}

/// Keep the tokens the startup fetch carried, as a mint would have.
fn adopt_startup_tokens(servers: &[ServerAddress]) {
    let directory = crate::persistence::store::storage_directory();
    for server in servers {
        let (Some(token), Some(ends)) = (&server.token, server.token_expires_at) else {
            continue;
        };
        if token.is_empty() || ends - now_ms() <= TOKEN_MARGIN_MS {
            continue;
        }
        if let Ok(mut cache) = token_cache().lock() {
            cache.insert(server.id.clone(), (token.clone(), ends));
        }
        for url in server.addresses() {
            if let Err(error) = console_core::utils::server_auth_store::save_account_token(
                &directory, &url, token, ends,
            ) {
                log::warn!("Could not save a server token: {error}");
            }
        }
    }
}

impl ConsoleDesktopApp {
    pub fn is_signed_in(&self, cx: &gpui::App) -> bool {
        // The harness seeds a dummy account session; its token was never
        // issued, so a control-plane 401 would sign it out again. Treat it
        // as signed in locally — the screen is for screenshots, not auth.
        if std::env::var_os("CONSOLE_HARNESS_ACCOUNT").is_some() {
            return true;
        }
        self.account.read(cx).session.is_some()
    }

    /// Harness only: a seeded dummy token must not be forgotten on a 401.
    fn harness_account() -> bool {
        std::env::var_os("CONSOLE_HARNESS_ACCOUNT").is_some()
    }

    pub(crate) fn load_account_session(&mut self, cx: &mut Context<Self>) {
        let directory = crate::persistence::store::storage_directory();
        let session = account::load_session(&directory);
        self.account.update(cx, |state, _| state.session = session);
    }

    /// The minimal startup fetch: ids and addresses only, so first loads can
    /// mint tokens at once. The full refresh still runs afterwards for the
    /// Account page. Settles the startup gate on success, failure, or
    /// sign-out.
    pub(crate) fn prime_startup_servers(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.account.read(cx).session.clone() else {
            cx.spawn(async move |_, _| mark_startup_ready().await)
                .detach();
            return;
        };
        cx.spawn(async move |entity, cx| {
            let result = AccountApi::default().server_addresses(&session.token).await;
            if let Ok(list) = &result {
                adopt_startup_tokens(list);
            }
            mark_startup_ready().await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| match result {
                        Ok(list) => this.account.update(cx, |state, cx| {
                            state.startup_servers = list;
                            cx.notify();
                        }),
                        Err(error) => {
                            if account::is_unauthorized(&error) {
                                this.forget_account(cx);
                            }
                        }
                    });
                }
            });
        })
        .detach();
    }

    fn set_account_error(&self, error: Option<String>, cx: &mut Context<Self>) {
        self.account.update(cx, |state, cx| {
            state.error = error;
            cx.notify();
        });
    }

    pub fn toggle_login_mode(&mut self, cx: &mut Context<Self>) {
        self.account.update(cx, |state, cx| {
            state.creating = !state.creating;
            state.error = None;
            cx.notify();
        });
    }

    pub fn toggle_password_visible(&mut self, cx: &mut Context<Self>) {
        let visible = self.account.update(cx, |state, cx| {
            state.password_visible = !state.password_visible;
            cx.notify();
            state.password_visible
        });
        self.login_inputs
            .password
            .update(cx, |input, cx| input.set_masked(!visible, cx));
    }

    /// Sign in, or create the account and then sign in.
    pub fn submit_login(&mut self, cx: &mut Context<Self>) {
        let creating = self.account.read(cx).creating;
        if self.account.read(cx).busy {
            return;
        }
        let name = self.login_inputs.name.read(cx).content().trim().to_string();
        let email = self
            .login_inputs
            .email
            .read(cx)
            .content()
            .trim()
            .to_string();
        let password = self.login_inputs.password.read(cx).content().to_string();
        let problem = if email.is_empty() {
            Some("Enter your email.")
        } else if password.is_empty() {
            Some("Enter your password.")
        } else if creating && name.is_empty() {
            Some("Enter your name.")
        } else if creating && password.len() < 8 {
            Some("Password must be at least 8 characters.")
        } else {
            None
        };
        if let Some(problem) = problem {
            self.set_account_error(Some(problem.to_string()), cx);
            return;
        }
        self.account.update(cx, |state, cx| {
            state.busy = true;
            state.error = None;
            cx.notify();
        });
        cx.spawn(async move |entity, cx| {
            let api = AccountApi::default();
            let result = async {
                if creating {
                    api.sign_up(&email, &password, &name).await?;
                }
                let device_id =
                    account::load_device_id(&crate::persistence::store::storage_directory());
                api.sign_in(
                    &email,
                    &password,
                    &device_display_name(),
                    "desktop",
                    &device_id,
                )
                .await
            }
            .await;
            let _ = cx.update(|cx| {
                let Some(app) = entity.upgrade() else { return };
                app.update(cx, |this, cx| match result {
                    Ok(session) => {
                        let directory = crate::persistence::store::storage_directory();
                        if let Err(error) = account::save_session(&directory, &session) {
                            log::warn!("Could not save the account sign-in: {error}");
                        }
                        this.account.update(cx, |state, cx| {
                            state.session = Some(session);
                            state.busy = false;
                            state.error = None;
                            cx.notify();
                        });
                        this.login_inputs
                            .password
                            .update(cx, |input, cx| input.clear(cx));
                        this.refresh_account_forced(cx);
                        cx.notify();
                    }
                    Err(error) => {
                        this.account.update(cx, |state, cx| {
                            state.busy = false;
                            state.error = Some(account::user_message(&error));
                            cx.notify();
                        });
                    }
                });
            });
        })
        .detach();
    }

    /// Reload the server list and pending approvals, save every account server
    /// as a connection, then check each one directly for the live badge.
    pub fn refresh_account(&mut self, cx: &mut Context<Self>) {
        self.refresh_account_inner(false, cx);
    }

    /// Reload the server list and re-check each server. Pass `force` after a
    /// change, or from the Refresh button, to ignore the freshness window;
    /// opening the page within a minute reuses what is already known.
    pub fn refresh_account_forced(&mut self, cx: &mut Context<Self>) {
        self.refresh_account_inner(true, cx);
    }

    fn refresh_account_inner(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(session) = self.account.read(cx).session.clone() else {
            return;
        };
        let state = self.account.read(cx);
        if state.loading {
            // Refresh pressed during a quiet check: show that one instead.
            if force {
                self.account.update(cx, |state, cx| {
                    state.loading_shown = true;
                    cx.notify();
                });
            }
            return;
        }
        if !force
            && state
                .refreshed_at
                .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60))
        {
            return;
        }
        self.account.update(cx, |state, cx| {
            state.loading = true;
            state.loading_shown = force || state.servers.is_empty();
            state.error = None;
            cx.notify();
        });
        cx.spawn(async move |entity, cx| {
            let api = AccountApi::default();
            let overview = api.overview(&session.token).await;
            let _ = cx.update(|cx| {
                let Some(app) = entity.upgrade() else { return };
                app.update(cx, |this, cx| match overview {
                    Ok(overview) => {
                        let list = overview.servers;
                        this.apply_account_servers(&list, &session, cx);
                        this.account.update(cx, |state, cx| {
                            // Keep the last known badges: a server is only "checking"
                            // on its first load, never on every visit.
                            state.live.retain(|id, _| list.iter().any(|s| &s.id == id));
                            for s in &list {
                                state
                                    .live
                                    .entry(s.id.clone())
                                    .or_insert(console_ui::settings::ServerLive::Checking);
                            }
                            state.refreshed_at = Some(std::time::Instant::now());
                            state.servers = list.clone();
                            if let Some(devices) = overview.devices {
                                state.devices = devices;
                            }
                            if let Some(pending) = overview.enrollments {
                                state.pending = pending;
                            }
                            if let Some(skills) = overview.skills {
                                state.skills = skills;
                            }
                            if let Some(prompts) = overview.prompts {
                                state.prompts = Some(prompts);
                            }
                            state.loading = false;
                            cx.notify();
                        });
                        this.check_account_servers_live(list, cx);
                    }
                    Err(error) => this.account_failed(error, cx),
                });
            });
        })
        .detach();
    }

    fn account_failed(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        if account::is_unauthorized(&error) && !Self::harness_account() {
            self.forget_account(cx);
            return;
        }
        self.account.update(cx, |state, cx| {
            // A failed load counts too, or the status loop retries every tick.
            state.refreshed_at = Some(std::time::Instant::now());
            state.loading = false;
            state.busy = false;
            state.error = Some(account::user_message(&error));
            cx.notify();
        });
    }

    /// Ask each server directly whether it answers, so the badge is live and
    /// not the control plane's last check-in.
    fn check_account_servers_live(&mut self, servers: Vec<AccountServer>, cx: &mut Context<Self>) {
        for server in servers {
            let env_id = format!("acct-{}", server.id);
            let current = self
                .environments
                .iter()
                .find(|e| e.id == env_id)
                .map(|e| e.url.clone())
                .unwrap_or_default();
            cx.spawn(async move |entity, cx| {
                let reachable = account::reachable_address(&server, &current).await;
                let up = reachable.is_some();
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            // Iroh may be blocked while the relay works: connect
                            // through whichever answers.
                            if let Some(address) = reachable
                                && address.trim_end_matches('/') != current.trim_end_matches('/')
                                && let Some(env) =
                                    this.environments.iter().find(|e| e.id == env_id).cloned()
                            {
                                let why = if account::route_name(&address) == "iroh" {
                                    "iroh answers"
                                } else {
                                    "iroh did not answer"
                                };
                                console_core::utils::sync_log::note(format!(
                                    "route {env_id}: {} -> {}: {why}",
                                    account::route_name(&current),
                                    account::route_name(&address),
                                ));
                                this.update_environment(env_id.clone(), env.name, address, cx);
                            }
                            let back = this.account.update(cx, |state, cx| {
                                let before = state.live.insert(
                                    server.id.clone(),
                                    if up {
                                        console_ui::settings::ServerLive::Online
                                    } else {
                                        console_ui::settings::ServerLive::Offline
                                    },
                                );
                                cx.notify();
                                up && before != Some(console_ui::settings::ServerLive::Online)
                                    && state.open_server.as_ref() == Some(&server.id)
                            });
                            if back {
                                this.account_remote_access(server.id.clone(), None, cx);
                            }
                        });
                    }
                });
            })
            .detach();
        }
    }

    /// Make the saved servers match the account's: add the new ones, rename and
    /// re-address the changed ones, drop the ones that left.
    fn apply_account_servers(
        &mut self,
        list: &[AccountServer],
        session: &AccountSession,
        cx: &mut Context<Self>,
    ) {
        let wanted: Vec<(&AccountServer, String)> = list
            .iter()
            .filter(|s| !s.base_url.is_empty())
            .map(|s| (s, format!("acct-{}", s.id)))
            .collect();
        let gone: Vec<String> = self
            .environments
            .iter()
            .filter(|e| e.id.starts_with("acct-") && !wanted.iter().any(|(_, id)| id == &e.id))
            .map(|e| e.id.clone())
            .collect();
        for id in gone {
            self.remove_environment(id, cx);
        }
        for (server, env_id) in wanted {
            match self.environments.iter().find(|e| e.id == env_id).cloned() {
                Some(existing) => {
                    // The saved address stays while it is one of the server's own:
                    // the live check may have moved it to the relay.
                    let known = server
                        .addresses()
                        .iter()
                        .any(|a| a.trim_end_matches('/') == existing.url.trim_end_matches('/'));
                    if existing.name != server.name || !known {
                        let url = if known {
                            existing.url
                        } else {
                            server.base_url.clone()
                        };
                        self.update_environment(env_id.clone(), server.name.clone(), url, cx);
                    }
                }
                None => {
                    self.environments
                        .push(crate::state::environments::Environment {
                            id: env_id.clone(),
                            name: server.name.clone(),
                            url: server.base_url.clone(),
                        });
                    self.save_persisted_environments();
                    self.load_environment_sessions(env_id.clone(), cx);
                    self.sync_bus_streams(cx);
                    crate::window::broadcast_settings_refresh(cx);
                }
            }
            self.install_server_token(
                env_id,
                server.id.clone(),
                server.base_url.clone(),
                session.clone(),
                cx,
            );
        }
        cx.notify();
    }

    /// Fetch this server's token and put it on its client.
    fn install_server_token(
        &mut self,
        env_id: String,
        server_id: String,
        url: String,
        session: AccountSession,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |_entity, _cx| {
            if let Some(token) = fresh_server_token_for_url(&session, &server_id, Some(&url)).await
            {
                let client = console_core::connections::shared()
                    .upsert(&env_id, &url, Some(token.clone()))
                    .await;
                client.set_auth_token(Some(token)).await;
            }
        })
        .detach();
    }

    /// Re-check while the Account page stays open. Ticks often because
    /// `refresh_account` itself holds to the one-minute window.
    pub(crate) fn start_account_status_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |entity, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(10))
                    .await;
                let _ = cx.update(|cx| {
                    let Some(app) = entity.upgrade() else { return };
                    app.update(cx, |this, cx| {
                        let on_account_page = this.settings_open
                            && this.settings_view.as_ref().is_some_and(|view| {
                                view.read(cx).active_tab()
                                    == console_ui::settings::SettingsTab::Account
                            });
                        if on_account_page {
                            this.refresh_account(cx);
                        }
                    });
                });
            }
        })
        .detach();
    }

    /// While this window is focused, keep account servers from buzzing the
    /// phone. Stops a few minutes after the last mouse or focus change, so a
    /// window left focused on an empty desk does not mute it.
    pub(crate) fn start_presence_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |entity, cx| {
            let mut last_mouse = gpui::Point::default();
            let mut moved_at = std::time::Instant::now();
            loop {
                let clients = cx.update(|cx| {
                    let app = entity.upgrade()?;
                    let handle = cx.active_window()?;
                    let mouse = handle
                        .update(cx, |_, window, _| window.mouse_position())
                        .ok()?;
                    if mouse != last_mouse {
                        last_mouse = mouse;
                        moved_at = std::time::Instant::now();
                    }
                    let this = app.read(cx);
                    (this.is_window_active && moved_at.elapsed().as_secs() < 180).then(|| {
                        this.environments
                            .iter()
                            .filter(|e| e.id.starts_with("acct-"))
                            .filter_map(|e| console_core::connections::shared().get(&e.id))
                            .collect::<Vec<_>>()
                    })
                });
                futures::future::join_all(
                    clients
                        .iter()
                        .flatten()
                        .map(|client| console_core::services::report_presence(client.transport())),
                )
                .await;
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(30))
                    .await;
            }
        })
        .detach();
    }

    /// Keep every account server's token current. Tokens end after 15 minutes,
    /// and the client is rebuilt only when a token changes.
    /// A server that fell back to the web route goes back to iroh once iroh
    /// answers again; nothing else would move it.
    pub(crate) fn start_route_recheck_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |entity, cx| {
            loop {
                cx.background_executor().timer(ROUTE_RECHECK).await;
                let wanted = cx.update(|cx| {
                    let app = entity.upgrade()?;
                    let this = app.read(cx);
                    let account = this.account.read(cx);
                    let irohs: Vec<(String, String)> = if account.servers.is_empty() {
                        account
                            .startup_servers
                            .iter()
                            .map(|s| (s.id.clone(), s.iroh_url.clone()))
                            .collect()
                    } else {
                        account
                            .servers
                            .iter()
                            .map(|s| (s.id.clone(), s.iroh_url.clone()))
                            .collect()
                    };
                    Some(
                        irohs
                            .into_iter()
                            .filter(|(_, iroh)| !iroh.is_empty())
                            .filter_map(|(id, iroh)| {
                                let env_id = format!("acct-{id}");
                                let current = this.env_url(&env_id)?;
                                (current.trim_end_matches('/') != iroh.trim_end_matches('/'))
                                    .then_some((env_id, iroh))
                            })
                            .collect::<Vec<_>>(),
                    )
                });
                let Some(wanted) = wanted else { continue };
                for (env_id, iroh) in wanted {
                    if !account::is_online(&iroh, account::IROH_PROBE).await {
                        continue;
                    }
                    cx.update(|cx| {
                        let Some(app) = entity.upgrade() else { return };
                        app.update(cx, |this, cx| {
                            // The switch rebuilds the server's client, which would
                            // cut a run in progress; wait for the next round.
                            let running = this.running_sessions.keys().any(|session| {
                                this.env_id_for_session(session).as_deref() == Some(env_id.as_str())
                            });
                            let Some(env) =
                                this.environments.iter().find(|e| e.id == env_id).cloned()
                            else {
                                return;
                            };
                            if running
                                || env.url.trim_end_matches('/') == iroh.trim_end_matches('/')
                            {
                                return;
                            }
                            console_core::utils::sync_log::note(format!(
                                "route {env_id}: {} -> iroh: iroh answers again",
                                account::route_name(&env.url),
                            ));
                            this.update_environment(env_id.clone(), env.name, iroh.clone(), cx);
                        });
                    });
                }
            }
        })
        .detach();
    }

    pub(crate) fn start_account_token_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |entity, cx| {
            let mut wakes = console_core::utils::wake::subscribe();
            loop {
                // Tokens last 15 minutes, so after a sleep they have ended; the
                // timer stood still during it and would leave them so for a minute.
                if super::event_bus::retry_delay(std::time::Duration::from_secs(60), &mut wakes, cx)
                    .await
                {
                    console_core::utils::sync_log::note("sign-in: woke, renewing server tokens");
                }
                let work = cx.update(|cx| {
                    let app = entity.upgrade()?;
                    let this = app.read(cx);
                    let session = this.account.read(cx).session.clone()?;
                    // Mint against the startup view when the full list has not
                    // loaded yet, so tokens stay current before the Account page.
                    let mut items: Vec<(String, String, String)> = this
                        .account
                        .read(cx)
                        .servers
                        .iter()
                        .filter(|s| !s.base_url.is_empty())
                        .map(|s| (format!("acct-{}", s.id), s.id.clone(), s.base_url.clone()))
                        .collect();
                    if items.is_empty() {
                        items = this
                            .account
                            .read(cx)
                            .startup_servers
                            .iter()
                            .map(|s| (format!("acct-{}", s.id), s.id.clone(), s.base_url.clone()))
                            .collect();
                    }
                    Some((session, items))
                });
                let Some((session, items)) = work else {
                    continue;
                };
                futures::future::join_all(items.into_iter().map(|(env_id, server_id, url)| {
                    let session = &session;
                    async move {
                        if let Some(token) =
                            fresh_server_token_for_url(session, &server_id, Some(&url)).await
                        {
                            let client = console_core::connections::shared()
                                .upsert(&env_id, &url, Some(token.clone()))
                                .await;
                            client.set_auth_token(Some(token)).await;
                        }
                    }
                }))
                .await;
            }
        })
        .detach();
    }

    pub fn revoke_device(&mut self, device_id: String, cx: &mut Context<Self>) {
        let Some(session) = self.account.read(cx).session.clone() else {
            return;
        };
        cx.spawn(async move |entity, cx| {
            let result = AccountApi::default()
                .revoke_device(&session.token, &device_id)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Err(error) = result {
                            this.account_failed(error, cx);
                        }
                        this.refresh_account_forced(cx);
                    });
                }
            });
        })
        .detach();
    }

    pub fn revoke_other_devices(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.account.read(cx).session.clone() else {
            return;
        };
        cx.spawn(async move |entity, cx| {
            let result = AccountApi::default()
                .revoke_other_devices(&session.token)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Err(error) = result {
                            this.account_failed(error, cx);
                        }
                        this.refresh_account_forced(cx);
                    });
                }
            });
        })
        .detach();
    }

    pub fn resolve_enrollment(&mut self, id: String, approve: bool, cx: &mut Context<Self>) {
        let Some(session) = self.account.read(cx).session.clone() else {
            return;
        };
        cx.spawn(async move |entity, cx| {
            let result = AccountApi::default()
                .resolve_enrollment(&session.token, &id, approve)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Err(error) = result {
                            this.account_failed(error, cx);
                        }
                        this.refresh_account_forced(cx);
                    });
                }
            });
        })
        .detach();
    }

    pub fn open_add_server(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.account.read(cx).session.clone() else {
            return;
        };
        let watch = cx.spawn(async move |entity, cx| {
            let api = AccountApi::default();
            loop {
                let servers = api.servers(&session.token).await;
                let pending = api.pending(&session.token).await;
                let open = cx.update(|cx| {
                    let app = entity.upgrade()?;
                    app.update(cx, |this, cx| this.apply_new_machines(servers, pending, cx));
                    Some(())
                });
                if open.is_none() {
                    break;
                }
                cx.background_executor().timer(ADD_SERVER_POLL).await;
            }
        });
        self.account.update(cx, |state, cx| {
            state.add_server = Some(AddServer {
                known: None,
                joined: Vec::new(),
                copied: None,
                _watch: watch,
            });
            cx.notify();
        });
        self.create_enroll_code(cx);
    }

    fn apply_new_machines(
        &mut self,
        servers: anyhow::Result<Vec<AccountServer>>,
        pending: anyhow::Result<Vec<PendingEnrollment>>,
        cx: &mut Context<Self>,
    ) {
        let list = match servers {
            Ok(list) => list,
            Err(error) => {
                if account::is_unauthorized(&error) {
                    self.account_failed(error, cx);
                }
                return;
            }
        };
        let changed = self.account.update(cx, |state, cx| {
            if let Ok(pending) = pending {
                state.pending = pending;
            }
            if let Some(add) = state.add_server.as_mut() {
                match &add.known {
                    None => add.known = Some(list.iter().map(|s| s.id.clone()).collect()),
                    Some(known) => {
                        add.joined = list
                            .iter()
                            .filter(|s| !known.contains(&s.id))
                            .map(|s| s.name.clone())
                            .collect();
                    }
                }
            }
            cx.notify();
            // A new server has no address until it first checks in.
            list.len() != state.servers.len()
                || list.iter().any(|s| {
                    !state
                        .servers
                        .iter()
                        .any(|k| k.id == s.id && k.base_url == s.base_url)
                })
        });
        if changed {
            self.refresh_account_forced(cx);
        }
    }

    pub fn open_server_rename(&mut self, id: String, device: bool, cx: &mut Context<Self>) {
        self.account.update(cx, |state, cx| {
            state.rename_server = Some(ServerRename {
                id,
                device,
                busy: false,
                error: None,
            });
            cx.notify();
        });
    }

    /// Read a server's internet settings, apply one change, or test them.
    pub fn account_internet(
        &mut self,
        id: String,
        action: Option<console_ui::settings::InternetAction>,
        cx: &mut Context<Self>,
    ) {
        use console_ui::settings::InternetAction;
        if matches!(action, Some(InternetAction::Test)) {
            if self
                .account
                .read(cx)
                .internet
                .get(&id)
                .is_some_and(|e| e.loading)
            {
                return;
            }
            self.account.update(cx, |state, cx| {
                let entry = state.internet.entry(id.clone()).or_default();
                entry.revision += 1;
                entry.loading = true;
                entry.test = Some("Testing…".into());
                cx.notify();
            });
            self.spawn_internet(id, action, cx);
            return;
        }
        if action.is_none() {
            self.account.update(cx, |state, cx| {
                let entry = state.internet.entry(id.clone()).or_default();
                entry.revision += 1;
                entry.loading = true;
                cx.notify();
            });
            self.spawn_internet(id, None, cx);
            return;
        }
        let started = self.account.update(cx, |state, cx| {
            let entry = state.internet.entry(id.clone()).or_default();
            match &action {
                Some(InternetAction::Share(on)) => {
                    if let Some(status) = &mut entry.status {
                        status.share = *on;
                    }
                    entry.toggles.begin("share".into(), *on)
                }
                Some(InternetAction::Fallback(on)) => {
                    if let Some(status) = &mut entry.status {
                        status.fallback = Some(*on);
                    }
                    entry.toggles.begin("fallback".into(), *on)
                }
                Some(InternetAction::Via(via)) => {
                    if let Some(status) = &mut entry.status {
                        status.via = via.clone();
                    }
                    entry.toggles.begin("via".into(), true)
                }
                _ => None,
            }
        });
        if started.is_some() {
            self.spawn_internet(id, action, cx);
        }
    }

    /// Run the one internet request for a server, then the toggle queued behind it.
    fn spawn_internet(
        &self,
        id: String,
        action: Option<console_ui::settings::InternetAction>,
        cx: &mut Context<Self>,
    ) {
        use console_core::services::{egress_status, test_egress, update_egress};
        use console_ui::settings::InternetAction;
        let Some(client) = console_core::connections::shared().get(&format!("acct-{id}")) else {
            return;
        };
        let opening = action.is_none();
        let revision = self
            .account
            .read(cx)
            .internet
            .get(&id)
            .map(|e| e.revision)
            .unwrap_or_default();
        cx.spawn(async move |app, cx| {
            let transport = client.transport();
            let mut test = None;
            let result = match action {
                None => egress_status(transport).await.map(Some),
                Some(InternetAction::Share(on)) => {
                    update_egress(transport, serde_json::json!({ "share": on }))
                        .await
                        .map(Some)
                }
                Some(InternetAction::Via(via)) => {
                    update_egress(transport, serde_json::json!({ "via": via }))
                        .await
                        .map(Some)
                }
                Some(InternetAction::Fallback(on)) => {
                    update_egress(transport, serde_json::json!({ "fallback": on }))
                        .await
                        .map(Some)
                }
                Some(InternetAction::Test) => test_egress(transport).await.map(|ip| {
                    test = Some(format!("Websites see {ip}"));
                    None
                }),
            };
            let next = app.update(cx, |this: &mut Self, cx| {
                let next = this.account.update(cx, |state, cx| {
                    let entry = state.internet.entry(id.clone()).or_default();
                    entry.loading = false;
                    entry.test = test;
                    match result {
                        Ok(Some(status)) => entry.status = Some(status),
                        Ok(None) => {}
                        Err(error) => entry.error = Some(error.to_string()),
                    }
                    let next = entry.toggles.finish();
                    cx.notify();
                    next
                });
                this.refresh_browser_route(cx);
                next
            });
            if let Ok(Some((next_id, enabled))) = next {
                let _ = app.update(cx, |this: &mut Self, cx| {
                    let action = match next_id.as_str() {
                        "share" => InternetAction::Share(enabled),
                        "fallback" => InternetAction::Fallback(enabled),
                        _ => InternetAction::Via(
                            this.account
                                .read(cx)
                                .internet
                                .get(&id)
                                .and_then(|e| e.status.as_ref().map(|s| s.via.clone()))
                                .unwrap_or_default(),
                        ),
                    };
                    this.spawn_internet(id.clone(), Some(action), cx);
                });
            }
            if !opening {
                return;
            }
            // The server answers from its last check-in while it fetches a newer one.
            cx.background_executor()
                .timer(std::time::Duration::from_secs(3))
                .await;
            if let Ok(status) = egress_status(transport).await {
                let _ = app.update(cx, |this: &mut Self, cx| {
                    this.account.update(cx, |state, cx| {
                        if let Some(entry) = state.internet.get_mut(&id)
                            && entry.toggles.pending.is_none()
                            && entry.revision == revision
                        {
                            entry.status = Some(status);
                            cx.notify();
                        }
                    });
                });
            }
        })
        .detach();
    }

    /// Read whether other servers may work on a server, or change it.
    pub fn account_remote_access(
        &mut self,
        id: String,
        change: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if let Some(allow) = change {
            let started = self.account.update(cx, |state, cx| {
                let entry = state.remote_access.entry(id.clone()).or_default();
                if let Some(status) = &mut entry.status {
                    status.allow = allow;
                }
                entry.error = None;
                let started = entry.toggles.begin("allow".into(), allow).is_some();
                cx.notify();
                started
            });
            if started {
                self.spawn_remote_access(id, Some(allow), cx);
            }
            return;
        }
        if self
            .account
            .read(cx)
            .remote_access
            .get(&id)
            .is_some_and(|e| e.loading || e.toggles.pending.is_some())
        {
            return;
        }
        self.account.update(cx, |state, cx| {
            let entry = state.remote_access.entry(id.clone()).or_default();
            entry.revision += 1;
            entry.loading = true;
            entry.error = None;
            cx.notify();
        });
        self.spawn_remote_access(id, None, cx);
    }

    /// Run the one remote-access change for a server, then the toggle queued behind it.
    fn spawn_remote_access(&self, id: String, change: Option<bool>, cx: &mut Context<Self>) {
        use console_core::services::{remote_access, set_remote_access};
        let Some(client) = console_core::connections::shared().get(&format!("acct-{id}")) else {
            return;
        };
        let revision = self
            .account
            .read(cx)
            .remote_access
            .get(&id)
            .map(|e| e.revision)
            .unwrap_or_default();
        cx.spawn(async move |app, cx| {
            let transport = client.transport();
            let mut error = None;
            let answer = match change {
                None => remote_access(transport).await,
                Some(allow) => match set_remote_access(transport, allow).await {
                    // The change may have been saved even so: ask.
                    Err(failed) => {
                        error = Some(failed.to_string());
                        remote_access(transport).await
                    }
                    saved => saved,
                },
            };
            let next = app.update(cx, |this: &mut Self, cx| {
                let next = this.account.update(cx, |state, cx| {
                    let entry = state.remote_access.entry(id.clone()).or_default();
                    if entry.revision != revision {
                        return None;
                    }
                    entry.loading = false;
                    entry.error = error;
                    match answer {
                        Ok(status) => {
                            // Saved after all, so there is nothing to report.
                            if status.as_ref().map(|s| s.allow) == change {
                                entry.error = None;
                            }
                            entry.known = status.is_some();
                            entry.status = status;
                        }
                        Err(failed) => {
                            entry.status = None;
                            entry.error.get_or_insert(failed.to_string());
                        }
                    }
                    let next = entry.toggles.finish();
                    cx.notify();
                    next
                });
                next
            });
            if let Ok(Some((_, allow))) = next {
                let _ = app.update(cx, |this: &mut Self, cx| {
                    this.spawn_remote_access(id, Some(allow), cx)
                });
            }
        })
        .detach();
    }

    pub fn show_sync_page(&mut self, open: bool, cx: &mut Context<Self>) {
        self.account.update(cx, |state, cx| {
            state.sync_open = open;
            state.sync_selected = None;
            cx.notify();
        });
        if open {
            self.refresh_account_forced(cx);
        }
    }

    pub fn select_sync_item(&mut self, item: SyncItem, cx: &mut Context<Self>) {
        self.account.update(cx, |state, cx| {
            state.sync_selected = Some(item);
            cx.notify();
        });
    }

    /// `action` is `delete` or `restore`.
    pub fn delete_skill(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(session) = self.account.read(cx).session.clone() else {
            return;
        };
        cx.spawn(async move |entity, cx| {
            let result = AccountApi::default()
                .delete_skill(&session.token, &key)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Err(error) = result {
                            this.account_failed(error, cx);
                        } else {
                            this.account
                                .update(cx, |state, _| state.sync_selected = None);
                        }
                        this.refresh_account_forced(cx);
                    });
                }
            });
        })
        .detach();
    }

    pub fn dismiss_skill_import(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.account.read(cx).session.clone() else {
            return;
        };
        self.account.update(cx, |state, cx| {
            state.skills.import = None;
            cx.notify();
        });
        cx.spawn(async move |_, _| {
            let _ = AccountApi::default()
                .dismiss_skill_import(&session.token)
                .await;
        })
        .detach();
    }

    pub fn show_server_page(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if let Some(id) = &id {
            self.account_internet(id.clone(), None, cx);
            self.account_remote_access(id.clone(), None, cx);
        }
        self.account.update(cx, |state, cx| {
            // A result from an earlier visit may no longer be true.
            if let Some(id) = &id {
                state.updates.remove(id);
            }
            state.open_server = id;
            cx.notify();
        });
    }

    /// Ask a server whether it has a newer build, or with `apply` to install it.
    pub fn update_account_server(&mut self, id: String, apply: bool, cx: &mut Context<Self>) {
        use console_ui::settings::ServerUpdateState;
        let Some(client) = console_core::connections::shared().get(&format!("acct-{id}")) else {
            return;
        };
        self.account.update(cx, |state, cx| {
            state.updates.insert(id.clone(), ServerUpdateState::Busy);
            cx.notify();
        });
        let account = self.account.clone();
        cx.spawn(async move |_, cx| {
            let result = console_core::services::server_update(client.transport(), apply).await;
            let state = match result {
                Ok(update) => match update.state.as_str() {
                    "up_to_date" => ServerUpdateState::UpToDate,
                    "available" => ServerUpdateState::Available(update.latest),
                    "updating" => ServerUpdateState::Updating,
                    "disabled" => ServerUpdateState::Disabled,
                    "failed" => ServerUpdateState::Failed(
                        "The latest build failed on this server".to_string(),
                    ),
                    _ => ServerUpdateState::Failed("Could not check for updates".to_string()),
                },
                Err(error) => ServerUpdateState::Failed(error.to_string()),
            };
            let _ = cx.update(|cx| {
                account.update(cx, |account, cx| {
                    account.updates.insert(id, state);
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub fn close_account_dialogs(&mut self, cx: &mut Context<Self>) {
        self.account.update(cx, |state, cx| {
            if state.add_server.is_some()
                || state.rename_server.is_some()
                || state.sync_selected.is_some()
            {
                state.add_server = None;
                state.rename_server = None;
                state.sync_selected = None;
                cx.notify();
            }
        });
    }

    /// Rename the server or device the Rename dialog is open on, for the whole
    /// account. The dialog stays open with the reason when that fails.
    pub fn rename_account_server(&mut self, name: String, cx: &mut Context<Self>) {
        let state = self.account.read(cx);
        let Some(session) = state.session.clone() else {
            return;
        };
        let Some((id, device)) = state
            .rename_server
            .as_ref()
            .filter(|rename| !rename.busy)
            .map(|rename| (rename.id.clone(), rename.device))
        else {
            return;
        };
        self.account.update(cx, |state, cx| {
            if let Some(rename) = state.rename_server.as_mut() {
                rename.busy = true;
                rename.error = None;
            }
            cx.notify();
        });
        cx.spawn(async move |entity, cx| {
            let api = AccountApi::default();
            let result = if device {
                api.rename_device(&session.token, &id, &name).await
            } else {
                api.rename_server(&session.token, &id, &name).await
            };
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| match result {
                        Ok(()) if device => {
                            this.close_account_dialogs(cx);
                            this.refresh_account_forced(cx);
                        }
                        Ok(()) => this.apply_server_rename(id, name, cx),
                        Err(error) if account::is_unauthorized(&error) => {
                            this.account_failed(error, cx)
                        }
                        Err(error) => this.account.update(cx, |state, cx| {
                            if let Some(rename) =
                                state.rename_server.as_mut().filter(|r| r.id == id)
                            {
                                rename.busy = false;
                                rename.error = Some(account::user_message(&error));
                            }
                            cx.notify();
                        }),
                    });
                }
            });
        })
        .detach();
    }

    fn apply_server_rename(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        self.account.update(cx, |state, cx| {
            if let Some(server) = state.servers.iter_mut().find(|s| s.id == id) {
                server.name = name.clone();
            }
            if state.rename_server.as_ref().is_some_and(|r| r.id == id) {
                state.rename_server = None;
            }
            cx.notify();
        });
        let env_id = format!("acct-{id}");
        if let Some(env) = self.environments.iter().find(|e| e.id == env_id).cloned() {
            self.update_environment(env_id, name, env.url, cx);
        }
        cx.notify();
    }

    pub fn create_enroll_code(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.account.read(cx).session.clone() else {
            return;
        };
        self.account.update(cx, |state, cx| {
            state.code = None;
            state.error = None;
            cx.notify();
        });
        cx.spawn(async move |entity, cx| {
            let result = AccountApi::default()
                .create_enroll_code(&session.token)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| match result {
                        Ok(code) => this.account.update(cx, |state, cx| {
                            state.code = Some(code);
                            cx.notify();
                        }),
                        Err(error) => this.account_failed(error, cx),
                    });
                }
            });
        })
        .detach();
    }

    pub fn revoke_account_server(&mut self, server_id: String, cx: &mut Context<Self>) {
        let Some(session) = self.account.read(cx).session.clone() else {
            return;
        };
        cx.spawn(async move |entity, cx| {
            let result = AccountApi::default()
                .revoke_server(&session.token, &server_id)
                .await;
            token_cache().lock().ok().map(|mut c| c.remove(&server_id));
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Err(error) = result {
                            this.account_failed(error, cx);
                        }
                        this.refresh_account_forced(cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Sign out: tell the control plane, then forget the account and the
    /// servers that came with it.
    pub fn sign_out_account(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.account.read(cx).session.clone() {
            cx.background_executor()
                .spawn(async move {
                    let _ = AccountApi::default().sign_out(&session.token).await;
                })
                .detach();
        }
        self.forget_account(cx);
    }

    /// Drop the saved sign-in and the account's servers from this device.
    fn forget_account(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |_, _| mark_startup_ready().await)
            .detach();
        let directory = crate::persistence::store::storage_directory();
        account::clear_session(&directory);
        if let Ok(mut cache) = token_cache().lock() {
            cache.clear();
        }
        let ids: Vec<String> = self
            .environments
            .iter()
            .filter(|e| e.id.starts_with("acct-"))
            .map(|e| e.id.clone())
            .collect();
        for id in ids {
            self.remove_environment(id, cx);
        }
        self.settings_open = false;
        self.account.update(cx, |state, cx| {
            *state = AccountState::default();
            cx.notify();
        });
        cx.notify();
    }
}

/** The name this install signs in as, e.g. the host name. */
fn device_display_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("HOSTNAME")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_else(|| "Desktop".to_string())
}
