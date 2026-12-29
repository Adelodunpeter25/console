//! MCP settings tab: server list, add/edit modal, connect (including the
//! client-loopback OAuth flow) and the advertised-tools accordion. Owned by
//! `SettingsWindow` as a single `mcp` field; rendering delegates here so
//! this flow lives next to its state instead of inside the window file.
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long a server may take to connect or ask for a sign-in.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the server may take to finish a sign-in the browser completed.
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(90);
/// The event bus reports each step at once; this covers older servers and a
/// dropped stream.
const RECHECK: Duration = Duration::from_secs(2);

const TIMEOUT_MSG: &str = "The local sign-in listener timed out before the browser returned. Return to Console and try again.";

use console_core::signals;
use console_core::types::mcp::{
    McpAuthType, McpConnectionStatus, McpServerConfig, McpToolInfo, McpTransportType,
};
use console_ui::input::ComposerInput;
use console_ui::settings::{McpModalMode, McpPage};
use gpui::{App, AppContext, Context, Entity, IntoElement, Window};

use crate::settings_window::SettingsWindow;
use crate::state::ConsoleDesktopApp;

pub struct McpTabState {
    app: gpui::WeakEntity<ConsoleDesktopApp>,
    pub servers: Vec<McpServerConfig>,
    pub is_modal_open: bool,
    pub modal_mode: McpModalMode,
    pub selected_transport: McpTransportType,
    pub selected_auth: McpAuthType,
    /// `None` hides the choice: the server is too old to have it.
    pub selected_keep_alive: Option<bool>,
    pub name_input: Entity<ComposerInput>,
    pub url_input: Entity<ComposerInput>,
    pub command_input: Entity<ComposerInput>,
    pub args_input: Entity<ComposerInput>,
    pub env_input: Entity<ComposerInput>,
    /// The static-auth secret. The server stores it and never sends it
    /// back, so this field is always empty when a server is opened for
    /// editing: an empty field leaves the stored token alone.
    pub token_input: Entity<ComposerInput>,
    pub expanded_server_id: Option<String>,
    /// The expanded server's tools; `None` while they load.
    pub expanded_tools: Option<Vec<McpToolInfo>>,
    pub action_error: Option<String>,
    pub is_submitting: bool,
    pub is_loading: bool,
}

impl McpTabState {
    pub fn new(
        app: gpui::WeakEntity<ConsoleDesktopApp>,
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let name_input = cx.new(|cx| {
            let mut input = ComposerInput::new(window, cx);
            input.set_placeholder("e.g. atlassian, filesystem", cx);
            input
        });
        let url_input = cx.new(|cx| {
            let mut input = ComposerInput::new(window, cx);
            input.set_placeholder("https://mcp.atlassian.com/v2/mcp", cx);
            input
        });
        let command_input = cx.new(|cx| {
            let mut input = ComposerInput::new(window, cx);
            input.set_placeholder("npx, uvx, docker, or path to binary", cx);
            input
        });
        let args_input = cx.new(|cx| {
            let mut input = ComposerInput::new(window, cx);
            input.set_placeholder(
                "-y @modelcontextprotocol/server-filesystem /path/to/folder",
                cx,
            );
            input
        });
        let env_input = cx.new(|cx| {
            let mut input = ComposerInput::new(window, cx);
            input.set_placeholder("API_KEY=xyz, DEBUG=true", cx);
            input
        });
        let token_input = cx.new(|cx| {
            let mut input = ComposerInput::new(window, cx);
            input.set_placeholder("Bearer token (stored server-side, never shown again)", cx);
            input
        });
        Self {
            app,
            servers: Vec::new(),
            is_modal_open: false,
            modal_mode: McpModalMode::Add,
            selected_transport: McpTransportType::Stdio,
            selected_auth: McpAuthType::None,
            selected_keep_alive: Some(false),
            name_input,
            url_input,
            command_input,
            args_input,
            env_input,
            token_input,
            expanded_server_id: None,
            expanded_tools: None,
            action_error: None,
            is_submitting: false,
            is_loading: false,
        }
    }

    pub fn fetch_mcp_servers(&mut self, cx: &mut Context<SettingsWindow>) {
        let Some(app_entity) = self.app.upgrade() else {
            return;
        };
        let server = app_entity.read(cx).settings_server_id();
        let client = app_entity.read(cx).client_for_selected_server();
        self.fetch_mcp_servers_for(server, client, cx);
    }

    /// Fetch MCP servers using a pre-resolved server id and client so callers
    /// inside an `app.update` closure never re-borrow `app`.
    pub fn fetch_mcp_servers_for(
        &mut self,
        server: Option<String>,
        client: console_core::ConsoleClient,
        cx: &mut Context<SettingsWindow>,
    ) {
        self.is_loading = true;
        cx.notify();
        let app = self.app.clone();
        cx.spawn(async move |entity, cx| {
            let result = client.mcp.list_servers().await;
            let _ = cx.update(|cx| {
                let still_shown = app
                    .upgrade()
                    .is_some_and(|app| app.read(cx).settings_still_shows(&server));
                if !still_shown {
                    return;
                }
                let _ = entity.update(cx, |window: &mut SettingsWindow, cx| {
                    window.mcp.apply_server_list(result);
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub fn fetch_mcp_servers_with_client(
        &mut self,
        client: console_core::ConsoleClient,
        cx: &mut Context<SettingsWindow>,
    ) {
        self.is_loading = true;
        cx.notify();
        cx.spawn(async move |entity, cx| {
            let result = client.mcp.list_servers().await;
            let _ = cx.update(|cx| {
                let _ = entity.update(cx, |window: &mut SettingsWindow, cx| {
                    window.mcp.apply_server_list(result);
                    cx.notify();
                });
            });
        })
        .detach();
    }

    /// Loads the tools of the server just expanded. An older server has
    /// already sent them with the list.
    fn fetch_expanded_tools(&mut self, id: String, cx: &mut Context<SettingsWindow>) {
        self.expanded_tools = self
            .servers
            .iter()
            .find(|s| s.id == id)
            .filter(|s| !s.tools.is_empty())
            .map(|s| s.tools.clone());
        if self.expanded_tools.is_some() {
            return;
        }
        let Some(app_entity) = self.app.upgrade() else {
            return;
        };
        let server = app_entity.read(cx).settings_server_id();
        let client = app_entity.read(cx).client_for_selected_server();
        let app = self.app.clone();
        cx.spawn(async move |entity, cx| {
            let result = client.mcp.server_tools(&id).await;
            let _ = cx.update(|cx| {
                let still_shown = app
                    .upgrade()
                    .is_some_and(|app| app.read(cx).settings_still_shows(&server));
                if !still_shown {
                    return;
                }
                let _ = entity.update(cx, |window: &mut SettingsWindow, cx| {
                    if window.mcp.expanded_server_id.as_deref() != Some(id.as_str()) {
                        return;
                    }
                    match result {
                        Ok(tools) => window.mcp.expanded_tools = Some(tools),
                        Err(e) => {
                            window.mcp.expanded_server_id = None;
                            window.mcp.action_error = Some(format!("Failed to load tools: {}", e));
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn apply_server_list(&mut self, result: anyhow::Result<Vec<McpServerConfig>>) {
        self.is_loading = false;
        match result {
            Ok(servers) => {
                self.servers = servers;
                self.action_error = None;
            }
            Err(e) => self.action_error = Some(format!("Failed to load servers: {}", e)),
        }
    }
}

/// The callbacks the add/edit MCP server form needs.
///
/// The form is a dialog over the settings, so it is built apart from the
/// list it sits on top of.
struct McpModalCallbacks {
    on_open_add: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_open_edit: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_close_modal: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_select_transport: Rc<dyn Fn(McpTransportType, &mut Window, &mut App) + 'static>,
    on_select_auth: Rc<dyn Fn(McpAuthType, &mut Window, &mut App) + 'static>,
    on_select_keep_alive: Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>,
    on_save: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl McpTabState {
    fn modal_callbacks(&self, cx: &mut Context<SettingsWindow>) -> McpModalCallbacks {
        let on_open_add: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            let name_input = self.name_input.clone();
            let url_input = self.url_input.clone();
            let command_input = self.command_input.clone();
            let args_input = self.args_input.clone();
            let env_input = self.env_input.clone();
            let token_input = self.token_input.clone();
            Rc::new(move |_w: &mut Window, cx: &mut App| {
                name_input.update(cx, |input, cx| input.clear(cx));
                url_input.update(cx, |input, cx| input.clear(cx));
                command_input.update(cx, |input, cx| input.clear(cx));
                args_input.update(cx, |input, cx| input.clear(cx));
                env_input.update(cx, |input, cx| input.clear(cx));
                token_input.update(cx, |input, cx| {
                    input.set_placeholder(
                        "Bearer token (stored server-side, never shown again)",
                        cx,
                    );
                    input.clear(cx);
                });
                entity.update(cx, |this, cx| {
                    this.mcp.is_modal_open = true;
                    this.mcp.modal_mode = McpModalMode::Add;
                    this.mcp.selected_transport = McpTransportType::Stdio;
                    this.mcp.selected_auth = McpAuthType::None;
                    this.mcp.selected_keep_alive = Some(false);
                    this.mcp.action_error = None;
                    cx.notify();
                });
            })
        };

        let on_open_edit: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            let name_input = self.name_input.clone();
            let url_input = self.url_input.clone();
            let command_input = self.command_input.clone();
            let args_input = self.args_input.clone();
            let env_input = self.env_input.clone();
            let token_input = self.token_input.clone();
            Rc::new(move |server_id: String, _w: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    if let Some(srv) = this.mcp.servers.iter().find(|s| s.id == server_id) {
                        name_input.update(cx, |input, cx| input.set_content(srv.name.clone(), cx));
                        url_input.update(cx, |input, cx| {
                            input.set_content(srv.url.clone().unwrap_or_default(), cx)
                        });
                        command_input.update(cx, |input, cx| {
                            input.set_content(srv.command.clone().unwrap_or_default(), cx)
                        });
                        args_input
                            .update(cx, |input, cx| input.set_content(srv.args.join(" "), cx));
                        let env_str = srv
                            .env
                            .iter()
                            .map(|(k, v)| format!("{}={}", k, v))
                            .collect::<Vec<_>>()
                            .join(", ");
                        env_input.update(cx, |input, cx| input.set_content(env_str, cx));
                        // The stored token is never echoed back, so the
                        // field starts empty: leaving it empty keeps it.
                        token_input.update(cx, |input, cx| {
                            input.set_placeholder("Leave blank to keep the stored token", cx);
                            input.clear(cx);
                        });

                        this.mcp.is_modal_open = true;
                        this.mcp.modal_mode = McpModalMode::Edit(server_id.clone());
                        this.mcp.selected_transport = srv.transport.clone();
                        this.mcp.selected_auth = srv.auth_type.clone();
                        this.mcp.selected_keep_alive = srv.keep_alive;
                        this.mcp.action_error = None;
                        cx.notify();
                    }
                });
            })
        };

        let on_close_modal: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            Rc::new(move |_w: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    this.mcp.is_modal_open = false;
                    this.mcp.action_error = None;
                    cx.notify();
                });
            })
        };

        let on_select_transport: Rc<dyn Fn(McpTransportType, &mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            Rc::new(move |transport, _w: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    this.mcp.selected_transport = transport;
                    cx.notify();
                });
            })
        };

        let on_select_auth: Rc<dyn Fn(McpAuthType, &mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            Rc::new(move |auth, _w: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    this.mcp.selected_auth = auth;
                    cx.notify();
                });
            })
        };

        let on_select_keep_alive: Rc<dyn Fn(bool, &mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            Rc::new(move |keep_alive, _w: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    this.mcp.selected_keep_alive = Some(keep_alive);
                    cx.notify();
                });
            })
        };

        let on_save: Rc<dyn Fn(&mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            let app_handle = self.app.clone();
            let name_input = self.name_input.clone();
            let url_input = self.url_input.clone();
            let command_input = self.command_input.clone();
            let args_input = self.args_input.clone();
            let env_input = self.env_input.clone();
            let token_input = self.token_input.clone();

            Rc::new(move |_w: &mut Window, cx: &mut App| {
                let Some(app) = app_handle.upgrade() else {
                    return;
                };
                let client = app.read(cx).client_for_selected_server();
                let name = name_input.read(cx).content().trim().to_string();
                let url = url_input.read(cx).content().trim().to_string();
                let cmd = command_input.read(cx).content().trim().to_string();
                let args_str = args_input.read(cx).content().trim().to_string();
                let env_str = env_input.read(cx).content().trim().to_string();
                let token_str = token_input.read(cx).content().trim().to_string();

                if name.is_empty() {
                    entity.update(cx, |this, cx| {
                        this.mcp.action_error = Some("Server name is required".to_string());
                        cx.notify();
                    });
                    return;
                }

                let args = if args_str.is_empty() {
                    Vec::new()
                } else {
                    args_str.split_whitespace().map(String::from).collect()
                };

                let env = if env_str.is_empty() {
                    Vec::new()
                } else {
                    env_str
                        .split(',')
                        .filter_map(|pair| {
                            let mut parts = pair.splitn(2, '=');
                            let k = parts.next()?.trim().to_string();
                            let v = parts.next().unwrap_or("").trim().to_string();
                            if k.is_empty() { None } else { Some((k, v)) }
                        })
                        .collect()
                };

                let (transport, auth, keep_alive, id) = {
                    let w = entity.read(cx);
                    let t = w.mcp.selected_transport.clone();
                    let a = w.mcp.selected_auth.clone();
                    let srv_id = match &w.mcp.modal_mode {
                        McpModalMode::Add => name
                            .to_lowercase()
                            .replace(' ', "-")
                            .replace(|c: char| !c.is_alphanumeric() && c != '-', ""),
                        McpModalMode::Edit(id) => id.clone(),
                    };
                    (t, a, w.mcp.selected_keep_alive, srv_id)
                };

                let server = McpServerConfig {
                    id,
                    name,
                    transport: transport.clone(),
                    url: if transport == McpTransportType::Http {
                        Some(url)
                    } else {
                        None
                    },
                    auth_type: auth.clone(),
                    command: if transport == McpTransportType::Stdio {
                        Some(cmd)
                    } else {
                        None
                    },
                    args,
                    env,
                    status: McpConnectionStatus::Disconnected,
                    auth_url: None,
                    tool_count: 0,
                    tools: Vec::new(),
                    keep_alive,
                    // A blank field keeps the stored token: the server
                    // only replaces it when a new one is sent.
                    token: if transport == McpTransportType::Http
                        && auth == McpAuthType::Static
                        && !token_str.is_empty()
                    {
                        Some(token_str)
                    } else {
                        None
                    },
                };

                entity.update(cx, |this, cx| {
                    this.mcp.is_submitting = true;
                    this.mcp.action_error = None;
                    cx.notify();
                });

                let entity_clone = entity.clone();
                cx.spawn(
                    async move |cx| match client.mcp.save_server(&server).await {
                        Ok(_) => {
                            let updated_list = client.mcp.list_servers().await.unwrap_or_default();
                            let _ = cx.update(|cx| {
                                entity_clone.update(cx, |this, cx| {
                                    this.mcp.servers = updated_list;
                                    this.mcp.is_modal_open = false;
                                    this.mcp.is_submitting = false;
                                    cx.notify();
                                });
                            });
                        }
                        Err(e) => {
                            let _ = cx.update(|cx| {
                                entity_clone.update(cx, |this, cx| {
                                    this.mcp.action_error =
                                        Some(format!("Failed to save server: {}", e));
                                    this.mcp.is_submitting = false;
                                    cx.notify();
                                });
                            });
                        }
                    },
                )
                .detach();
            })
        };

        McpModalCallbacks {
            on_open_add,
            on_open_edit,
            on_close_modal,
            on_select_transport,
            on_select_auth,
            on_select_keep_alive,
            on_save,
        }
    }
}

impl McpTabState {
    pub fn render_mcp_tab(
        &self,
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> gpui::AnyElement {
        let _ = window;
        let modal = self.modal_callbacks(cx);

        let on_delete: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            let app_handle = self.app.clone();
            Rc::new(move |id: String, _w: &mut Window, cx: &mut App| {
                let Some(app) = app_handle.upgrade() else {
                    return;
                };
                let client = app.read(cx).client_for_selected_server();
                let entity_clone = entity.clone();
                cx.spawn(async move |cx| {
                    if client.mcp.delete_server(&id).await.is_ok() {
                        let updated_list = client.mcp.list_servers().await.unwrap_or_default();
                        let _ = cx.update(|cx| {
                            entity_clone.update(cx, |this, cx| {
                                this.mcp.servers = updated_list;
                                cx.notify();
                            });
                        });
                    }
                })
                .detach();
            })
        };

        let on_connect: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            let app_handle = self.app.clone();
            Rc::new(move |id: String, _w: &mut Window, cx: &mut App| {
                let Some(app) = app_handle.upgrade() else {
                    return;
                };
                let client = app.read(cx).client_for_selected_server();
                let entity_clone = entity.clone();
                let is_oauth = entity
                    .read(cx)
                    .mcp
                    .servers
                    .iter()
                    .find(|s| s.id == id)
                    .is_some_and(|s| s.auth_type == McpAuthType::Oauth2);
                // Optimistically set to Connecting
                entity.update(cx, |this, cx| {
                    if let Some(s) = this.mcp.servers.iter_mut().find(|s| s.id == id) {
                        s.status = McpConnectionStatus::Connecting;
                        cx.notify();
                    }
                });
                cx.spawn(async move |cx| {
                    // A previous attempt may still own the server's pending
                    // OAuth flow with a now-dead redirect port. Cancel it
                    // before binding a fresh loopback so the new redirect
                    // URI is the one the server actually uses.
                    if is_oauth {
                        let _ = client.mcp.reset_auth(&id).await;
                    }
                    // Client-owned loopback, bound before connect
                    // so the redirect URI is known up front. Falls
                    // back to server loopback when the bind fails.
                    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).ok();
                    let redirect_uri: Option<String> = listener
                        .as_ref()
                        .and_then(|l| l.local_addr().ok())
                        .map(|a| format!("http://127.0.0.1:{}/callback", a.port()));
                    if let Err(e) = client.mcp.start_connect(&id, redirect_uri.as_deref()).await {
                        let _ = cx.update(|cx| {
                            entity_clone.update(cx, |this, cx| {
                                if let Some(s) = this.mcp.servers.iter_mut().find(|s| s.id == id) {
                                    s.status = McpConnectionStatus::Error(e.to_string());
                                    cx.notify();
                                }
                            });
                        });
                        return;
                    }
                    // Follow the server until it leaves `connecting` —
                    // connected, failed, or waiting on the browser.
                    let key = signals::mcp_server(&id);
                    let deadline = Instant::now() + SETTLE_TIMEOUT;
                    let mut auth_url: Option<String> = None;
                    let mut done = false;
                    while Instant::now() < deadline {
                        let seen = signals::count(&key);
                        match client.mcp.list_servers().await {
                            Ok(list) => {
                                let terminal =
                                    list.iter().find(|s| s.id == id).map(|s| match &s.status {
                                        McpConnectionStatus::NeedsAuth => {
                                            auth_url = s.auth_url.clone();
                                            true
                                        }
                                        McpConnectionStatus::Connecting => false,
                                        _ => {
                                            done = true;
                                            true
                                        }
                                    });
                                let _ = cx.update(|cx| {
                                    entity_clone.update(cx, |this, cx| {
                                        this.mcp.servers = list;
                                        cx.notify();
                                    });
                                });
                                if terminal == Some(true) {
                                    break;
                                }
                            }
                            Err(e) => {
                                let _ = cx.update(|cx| {
                                    entity_clone.update(cx, |this, cx| {
                                        if let Some(s) =
                                            this.mcp.servers.iter_mut().find(|s| s.id == id)
                                        {
                                            s.status = McpConnectionStatus::Error(e.to_string());
                                            cx.notify();
                                        }
                                    });
                                });
                                return;
                            }
                        }
                        signals::wait_for_change(&key, seen, RECHECK).await;
                    }
                    if done {
                        return;
                    }
                    let Some(auth_url) = auth_url else {
                        return;
                    };
                    // Without a client redirect the server owns the
                    // loopback: just open the URL and let the
                    // server-side flow finish on its own box.
                    if listener.is_none() {
                        let _ = cx.update(|cx| {
                            cx.open_url(&auth_url);
                        });
                        return;
                    }
                    let _ = cx.update(|cx| {
                        cx.open_url(&auth_url);
                    });
                    // Serve our own loopback, then forward the
                    // captured code+state into the pending server
                    // flow.
                    let forwarded: Result<(), String> = match listener {
                        Some(listener) => {
                            let captured = tokio::task::spawn_blocking(move || {
                                serve_mcp_callback_once(listener)
                            })
                            .await
                            .ok()
                            .flatten();
                            match captured {
                                Some((state, code, err_msg, iss)) => client
                                    .mcp
                                    .forward_oauth_callback(
                                        &id,
                                        &state,
                                        code.as_deref(),
                                        err_msg.as_deref(),
                                        iss.as_deref(),
                                    )
                                    .await
                                    .map_err(|err| format!("Sign-in failed: {err}")),
                                None => Err(TIMEOUT_MSG.to_string()),
                            }
                        }
                        None => Err(TIMEOUT_MSG.to_string()),
                    };
                    if let Err(message) = forwarded {
                        let _ = cx.update(|cx| {
                            entity_clone.update(cx, |this, cx| {
                                if let Some(s) = this.mcp.servers.iter_mut().find(|s| s.id == id) {
                                    s.status = McpConnectionStatus::Error(message);
                                    cx.notify();
                                }
                            });
                        });
                        return;
                    }
                    // The exchange runs server-side now; follow it to
                    // the terminal state.
                    let deadline = Instant::now() + EXCHANGE_TIMEOUT;
                    while Instant::now() < deadline {
                        let seen = signals::count(&key);
                        match client.mcp.list_servers().await {
                            Ok(list) => {
                                let terminal = list.iter().find(|s| s.id == id).map(|s| {
                                    !matches!(
                                        s.status,
                                        McpConnectionStatus::Connecting
                                            | McpConnectionStatus::NeedsAuth
                                    )
                                });
                                let _ = cx.update(|cx| {
                                    entity_clone.update(cx, |this, cx| {
                                        this.mcp.servers = list;
                                        cx.notify();
                                    });
                                });
                                if terminal == Some(true) {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                        signals::wait_for_change(&key, seen, RECHECK).await;
                    }
                })
                .detach();
            })
        };

        let on_disconnect: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            let app_handle = self.app.clone();
            Rc::new(move |id: String, _w: &mut Window, cx: &mut App| {
                let Some(app) = app_handle.upgrade() else {
                    return;
                };
                let client = app.read(cx).client_for_selected_server();
                let entity_clone = entity.clone();
                cx.spawn(async move |cx| {
                    if client.mcp.disconnect_server(&id).await.is_ok() {
                        let _ = cx.update(|cx| {
                            entity_clone.update(cx, |this, cx| {
                                if let Some(s) = this.mcp.servers.iter_mut().find(|s| s.id == id) {
                                    s.status = McpConnectionStatus::Disconnected;
                                    cx.notify();
                                }
                            });
                        });
                    }
                })
                .detach();
            })
        };

        let on_toggle_expand: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> = {
            let entity = cx.entity();
            Rc::new(move |id: String, _w: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    if this.mcp.expanded_server_id.as_deref() == Some(&id) {
                        this.mcp.expanded_server_id = None;
                    } else {
                        this.mcp.expanded_server_id = Some(id.clone());
                        this.mcp.fetch_expanded_tools(id, cx);
                    }
                    cx.notify();
                });
            })
        };

        McpPage {
            servers: self.servers.clone(),
            loading: self.is_loading,
            expanded_server_id: self.expanded_server_id.clone(),
            expanded_tools: self.expanded_tools.clone(),
            action_error: self.action_error.clone(),
            on_open_add: modal.on_open_add,
            on_open_edit: modal.on_open_edit,
            on_delete,
            on_connect,
            on_disconnect,
            on_toggle_expand,
        }
        .into_any_element()
    }

    /// The add/edit MCP server form, as a dialog over the settings.
    pub fn render_mcp_modal(
        &self,
        _window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> gpui::AnyElement {
        let modal = self.modal_callbacks(cx);
        console_ui::settings::McpModal {
            modal_mode: self.modal_mode.clone(),
            selected_transport: self.selected_transport.clone(),
            selected_auth: self.selected_auth.clone(),
            selected_keep_alive: self.selected_keep_alive,
            name_input: Some(self.name_input.clone()),
            url_input: Some(self.url_input.clone()),
            command_input: Some(self.command_input.clone()),
            args_input: Some(self.args_input.clone()),
            env_input: Some(self.env_input.clone()),
            token_input: Some(self.token_input.clone()),
            action_error: self.action_error.clone(),
            is_submitting: self.is_submitting,
            on_close_modal: modal.on_close_modal,
            on_select_transport: modal.on_select_transport,
            on_select_auth: modal.on_select_auth,
            on_select_keep_alive: modal.on_select_keep_alive,
            on_save: modal.on_save,
        }
        .into_any_element()
    }
}

/// Serves a single OAuth callback on an already-bound loopback listener and
/// returns (state, code, provider-error). Blocking with the server's 10-minute
/// auth window; meant for `spawn_blocking`. Mirrors the provider-login
/// listener in `state/auth.rs`.
fn serve_mcp_callback_once(
    listener: std::net::TcpListener,
) -> Option<(String, Option<String>, Option<String>, Option<String>)> {
    use std::io::{Read, Write};

    // Nonblocking accept so the deadline fires when nobody connects.
    if listener.set_nonblocking(true).is_err() {
        return None;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
    while std::time::Instant::now() < deadline {
        let (mut stream, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            }
        };
        // Accepted streams can inherit nonblocking mode on some platforms.
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(4)));
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            continue;
        }
        let request = String::from_utf8_lossy(&buf[..n]);
        if request.contains("GET /favicon.ico") {
            let response =
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(response.as_bytes());
            continue;
        }
        let mut code = None;
        let mut state = None;
        let mut err_msg = None;
        let mut iss = None;
        for line in request.lines() {
            if line.starts_with("GET ") {
                if let Some(path_and_query) = line.split_whitespace().nth(1)
                    && let Some(query) = path_and_query.split('?').nth(1)
                {
                    for part in query.split('&') {
                        let mut kv = part.splitn(2, '=');
                        match (kv.next(), kv.next()) {
                            (Some("code"), Some(v)) => {
                                code = Some(urlencoding::decode(v).unwrap_or_default().into_owned())
                            }
                            (Some("state"), Some(v)) => {
                                state =
                                    Some(urlencoding::decode(v).unwrap_or_default().into_owned())
                            }
                            (Some("error"), Some(v)) => {
                                err_msg =
                                    Some(urlencoding::decode(v).unwrap_or_default().into_owned())
                            }
                            (Some("iss"), Some(v)) => {
                                iss = Some(urlencoding::decode(v).unwrap_or_default().into_owned())
                            }
                            _ => {}
                        }
                    }
                }
                break;
            }
        }
        let ok = state.is_some() && (code.is_some() || err_msg.is_some());
        let html = if ok {
            "<!DOCTYPE html><html><body style='font-family:-apple-system,BlinkMacSystemFont,sans-serif;background:#18181b;color:#f4f4f5;display:flex;align-items:center;justify-content:center;height:90vh;'><div style='text-align:center;padding:32px;background:#27272a;border-radius:12px;border:1px solid #3f3f46;'><h2 style='margin:0 0 8px 0;color:#22c55e;'>Authentication successful!</h2><p style='margin:0;color:#a1a1aa;'>You can close this tab and return to Console.</p></div></body></html>"
        } else {
            "<!DOCTYPE html><html><body style='font-family:-apple-system,BlinkMacSystemFont,sans-serif;background:#18181b;color:#f4f4f5;display:flex;align-items:center;justify-content:center;height:90vh;'><div style='text-align:center;padding:32px;background:#27272a;border-radius:12px;border:1px solid #3f3f46;'><h2 style='margin:0 0 8px 0;color:#ef4444;'>Sign-in failed</h2><p style='margin:0;color:#a1a1aa;'>Return to Console and try again.</p></div></body></html>"
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
        if let Some(s) = state
            && (code.is_some() || err_msg.is_some())
        {
            return Some((s, code, err_msg, iss));
        }
    }
    None
}
