//! Inline card for an MCP App: the `ui://` view an MCP server declared for a
//! tool, rendered next to the call.
//!
//! The server builds a host page that frames the view in a sandboxed iframe
//! under the view's own CSP. The page is fetched here with the normal auth
//! headers and loaded as an HTML string, so the third-party view never sees a
//! token. The page talks back over `window.ipc`; every message carries a
//! per-load nonce, because the sandboxed view can reach the same bridge.
//! Non-macOS platforms keep the text result only.
//!
//! Scrolling: the native webview takes every wheel event over the card, so
//! the chat never sees them. The host page asks for `scrollHandoff`: the view
//! keeps the scroll it can use, and once it is at its top or bottom (or has
//! nothing to scroll) the page reports the rest as `wheel` messages, which
//! scroll the transcript through the row's wheel handler.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[cfg(target_os = "macos")]
use std::cell::RefCell;
#[cfg(target_os = "macos")]
use std::rc::Rc;

use console_core::{ConsoleClient, McpAppArtifact};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce,
    Styled, Window, div, prelude::*, px,
};

#[cfg(target_os = "macos")]
use crate::browser::host::{HostCallbacks, HostContent, SystemWebviewHost as WebviewHost};
#[cfg(target_os = "macos")]
use gpui::{DispatchPhase, HitboxBehavior, MouseDownEvent, canvas};

use crate::chat::html::WheelHandler;
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

const MAX_HEIGHT: f32 = 640.0;
const DEFAULT_HEIGHT: f32 = 360.0;

#[derive(Default)]
struct CardState {
    expanded: bool,
    decided: bool,
    measured_height: Option<f32>,
    page: Option<String>,
    loading: bool,
    error: Option<String>,
    nonce: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    client: Option<ConsoleClient>,
}

static CARDS: LazyLock<Mutex<HashMap<String, CardState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(target_os = "macos")]
thread_local! {
    static HOSTS: RefCell<HashMap<String, Rc<WebviewHost>>> = RefCell::new(HashMap::new());
}

/// Release a closed chat's MCP App cards and their webviews.
pub fn reset_session_mcp_app_cards(session_id: &str) {
    let prefix = format!("{session_id}:");
    #[cfg(target_os = "macos")]
    HOSTS.with(|h| {
        h.borrow_mut().retain(|key, host| {
            let stale = key.starts_with(&prefix);
            if stale {
                host.set_visible(false);
            }
            !stale
        });
    });
    if let Ok(mut map) = CARDS.lock() {
        map.retain(|key, _| !key.starts_with(&prefix));
    }
}

/// 128 random bits as hex. Only the sandboxed view must not guess it, and it
/// cannot read this process, so the OS random source is plenty.
fn new_nonce() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    if !filled {
        use std::hash::BuildHasher;
        let state = std::collections::hash_map::RandomState::new();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        bytes[..8].copy_from_slice(&state.hash_one(now).to_le_bytes());
        bytes[8..].copy_from_slice(&state.hash_one(now.wrapping_add(1)).to_le_bytes());
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn update_card(row: &str, f: impl FnOnce(&mut CardState)) {
    if let Ok(mut map) = CARDS.lock() {
        f(map.entry(row.to_string()).or_default());
    }
}

/// Starts fetching the host page once; the card re-renders when it lands.
fn ensure_page(
    row: &str,
    session_id: Option<&str>,
    artifact: &McpAppArtifact,
    stored: &StoredResult,
    is_dark: bool,
    cx: &mut App,
) {
    let Ok(mut map) = CARDS.lock() else {
        return;
    };
    let entry = map.entry(row.to_string()).or_default();
    if entry.page.is_some() || entry.loading || entry.error.is_some() {
        return;
    }
    let Some(client) = crate::chat::html::client_for_session(session_id) else {
        entry.error = Some("Not connected to a server.".to_string());
        return;
    };
    entry.loading = true;
    entry.nonce = new_nonce();
    entry.client = Some(client.clone());
    let request = serde_json::json!({
        "serverId": artifact.server_id,
        "tool": artifact.tool,
        "resourceUri": artifact.resource_uri,
        "theme": if is_dark { "dark" } else { "light" },
        "platform": "desktop",
        "maxHeight": MAX_HEIGHT as u32,
        "nonce": entry.nonce,
        "scrollHandoff": true,
        "toolInput": artifact.tool_input,
        "toolResult": artifact.tool_result,
        // History pages leave large payloads out; the server reads them by id.
        "sessionId": session_id,
        "messageId": stored.message_id,
        "callId": stored.call_id,
    });
    drop(map);

    let row_key = row.to_string();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _ = tx.send(client.mcp.app_view(&request).await);
    });
    cx.spawn(async move |cx| {
        let result = rx.await;
        let _ = cx.update(|cx| {
            update_card(&row_key, |entry| {
                entry.loading = false;
                match result {
                    Ok(Ok(page)) => entry.page = Some(page),
                    Ok(Err(err)) => entry.error = Some(err.to_string()),
                    Err(_) => entry.error = Some("The app view did not load.".to_string()),
                }
            });
            cx.refresh_windows();
        });
    })
    .detach();
}

#[cfg(target_os = "macos")]
fn respond(row: &str, id: u64, result: Result<serde_json::Value, String>) {
    let (ok, payload) = match result {
        Ok(value) => (true, value),
        Err(message) => (false, serde_json::Value::String(message)),
    };
    let script =
        format!("window.__consoleMcpHost&&window.__consoleMcpHost.respond({id},{ok},{payload});");
    HOSTS.with(|h| {
        if let Some(host) = h.borrow().get(row) {
            host.evaluate_script(&script);
        }
    });
}

/// One message from the host page, already checked against the nonce.
#[cfg(target_os = "macos")]
fn handle_ipc(row: &str, server_id: &str, val: serde_json::Value, cx: &mut App) {
    match val.get("kind").and_then(|k| k.as_str()).unwrap_or("") {
        "size" => {
            if let Some(h) = val.get("height").and_then(|h| h.as_f64()) {
                let clamped = (h as f32).clamp(40.0, MAX_HEIGHT);
                update_card(row, |entry| entry.measured_height = Some(clamped));
                cx.refresh_windows();
            }
        }
        "open-link" => {
            if let Some(link) = val.get("url").and_then(|u| u.as_str())
                && (link.starts_with("https://") || link.starts_with("http://"))
            {
                cx.open_url(link);
            }
        }
        "rpc" => {
            let Some(id) = val.get("id").and_then(|i| i.as_u64()) else {
                return;
            };
            let client = CARDS
                .lock()
                .ok()
                .and_then(|m| m.get(row).and_then(|e| e.client.clone()));
            let Some(client) = client else {
                respond(row, id, Err("Not connected to a server.".to_string()));
                return;
            };
            let request = serde_json::json!({
                "serverId": server_id,
                "method": val.get("method").cloned().unwrap_or_default(),
                "params": val.get("params").cloned().unwrap_or_default(),
            });
            let row_key = row.to_string();
            let (tx, rx) = tokio::sync::oneshot::channel();
            tokio::spawn(async move {
                let _ = tx.send(client.mcp.app_rpc(&request).await);
            });
            cx.spawn(async move |cx| {
                let result = match rx.await {
                    Ok(Ok(value)) => Ok(value),
                    Ok(Err(err)) => Err(err.to_string()),
                    Err(_) => Err("Request was dropped.".to_string()),
                };
                let _ = cx.update(|_| respond(&row_key, id, result));
            })
            .detach();
        }
        _ => {}
    }
}

#[cfg(target_os = "macos")]
struct HostGuard(Rc<WebviewHost>);

#[cfg(target_os = "macos")]
impl Drop for HostGuard {
    fn drop(&mut self) {
        self.0.set_visible(false);
    }
}

#[cfg(target_os = "macos")]
fn ensure_host(
    row: &str,
    server_id: &str,
    page: &str,
    nonce: &str,
    on_wheel: Option<WheelHandler>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Rc<WebviewHost>> {
    if let Some(existing) = HOSTS.with(|h| h.borrow().get(row).cloned()) {
        return Some(existing);
    }
    let row_key = row.to_string();
    let server = server_id.to_string();
    let expected_nonce = nonce.to_string();
    let ipc_cx = cx.to_async();
    let content = HostContent {
        user_agent: None,
        initialization_script: None,
        html: Some(page.to_string()),
        allow_navigation: None,
        on_ipc: Some(Box::new(move |body| {
            let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) else {
                return;
            };
            if val.get("nonce").and_then(|n| n.as_str()) != Some(expected_nonce.as_str()) {
                return;
            }
            // Scroll the view had no use for goes to the transcript.
            if val.get("kind").and_then(|k| k.as_str()) == Some("wheel") {
                let dy = val.get("dy").and_then(|d| d.as_f64()).unwrap_or(0.0) as f32;
                if let Some(handler) = on_wheel.clone()
                    && dy.is_finite()
                    && dy != 0.0
                {
                    let dy = dy.clamp(-4000.0, 4000.0);
                    let _ = ipc_cx.update(move |cx| {
                        handler(dy);
                        cx.refresh_windows();
                    });
                }
                return;
            }
            let row_key = row_key.clone();
            let server = server.clone();
            let _ = ipc_cx.update(move |cx| handle_ipc(&row_key, &server, val, cx));
        })),
        on_title: None,
        on_new_window_url: Some(Box::new(|_| {})),
    };
    let callbacks = HostCallbacks {
        on_responder_change: Box::new(|_| {}),
        on_nav_start: Box::new(|| {}),
        on_nav_finish: Box::new(|| {}),
        on_nav_error: Box::new(|_| {}),
    };
    let host = WebviewHost::create(window, content, callbacks).ok()?;
    let rc = Rc::new(host);
    HOSTS.with(|h| h.borrow_mut().insert(row.to_string(), rc.clone()));
    Some(rc)
}

/// Where the full tool result is stored, for cards whose payload the history
/// page left out.
#[derive(Default)]
struct StoredResult {
    call_id: Option<String>,
    message_id: Option<String>,
}

/// One inline card for a tool result that has an MCP App view.
#[derive(IntoElement)]
pub struct McpAppCard {
    row: String,
    session_id: Option<String>,
    artifact: McpAppArtifact,
    stored: StoredResult,
    on_wheel: Option<WheelHandler>,
    live: bool,
}

impl McpAppCard {
    pub fn new(
        row: impl Into<String>,
        session_id: Option<String>,
        artifact: McpAppArtifact,
    ) -> Self {
        Self {
            row: row.into(),
            session_id,
            artifact,
            stored: StoredResult::default(),
            on_wheel: None,
            live: false,
        }
    }

    /// The call and message ids of the stored tool result.
    pub fn stored_result(mut self, call_id: String, message_id: Option<String>) -> Self {
        self.stored = StoredResult {
            call_id: Some(call_id),
            message_id,
        };
        self
    }

    /// Where scrolling the view cannot use goes: the transcript's scroll.
    pub fn on_wheel(mut self, handler: Option<WheelHandler>) -> Self {
        self.on_wheel = handler;
        self
    }

    /// A result that arrives while its run is streaming opens itself.
    pub fn live(mut self, live: bool) -> Self {
        self.live = live;
        self
    }
}

impl RenderOnce for McpAppCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let expanded = CARDS
            .lock()
            .ok()
            .map(|mut m| {
                let entry = m.entry(self.row.clone()).or_default();
                if !entry.decided {
                    entry.decided = true;
                    entry.expanded = self.live && cfg!(target_os = "macos");
                }
                entry.expanded
            })
            .unwrap_or(false);
        if expanded {
            ensure_page(
                &self.row,
                self.session_id.as_deref(),
                &self.artifact,
                &self.stored,
                theme.is_dark,
                cx,
            );
        }
        let (measured_height, page, loading, error, nonce) = CARDS
            .lock()
            .ok()
            .and_then(|m| {
                m.get(&self.row).map(|s| {
                    (
                        s.measured_height,
                        s.page.clone(),
                        s.loading,
                        s.error.clone(),
                        s.nonce.clone(),
                    )
                })
            })
            .unwrap_or_default();
        let frame_height = measured_height.unwrap_or(DEFAULT_HEIGHT);
        let title = format!("{} app", self.artifact.tool);

        let row_toggle = self.row.clone();
        let header = div()
            .w_full()
            .px(px(12.0))
            .py(px(9.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .flex_1()
                    .child(app_icon(IconName::Package, 15.0, theme.accent))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text_tertiary)
                            .truncate()
                            .child(self.artifact.server_id.clone()),
                    ),
            )
            .when(cfg!(target_os = "macos"), |el| {
                el.child(
                    div()
                        .id(ElementId::Name(
                            format!("mcp-app-toggle-{}", self.row).into(),
                        ))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .hover(|s| s.bg(theme.overlay))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(theme.text_secondary)
                        .child(if expanded { "Collapse" } else { "Expand" })
                        .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                            #[cfg(target_os = "macos")]
                            HOSTS.with(|h| {
                                if let Some(host) = h.borrow().get(&row_toggle)
                                    && host.native_focus_within()
                                {
                                    host.focus_parent();
                                }
                            });
                            update_card(&row_toggle, |entry| {
                                entry.expanded = !entry.expanded;
                                entry.decided = true;
                                // A failed load gets a fresh try on the next expand.
                                if entry.expanded && entry.error.is_some() {
                                    entry.error = None;
                                }
                                #[cfg(target_os = "macos")]
                                if !entry.expanded {
                                    HOSTS.with(|h| {
                                        if let Some(host) = h.borrow().get(&row_toggle) {
                                            host.set_visible(false);
                                        }
                                    });
                                }
                            });
                            cx.refresh_windows();
                        }),
                )
            });

        let message = |text: String| {
            div()
                .px(px(12.0))
                .py(px(12.0))
                .text_size(px(12.5))
                .text_color(theme.text_tertiary)
                .child(text)
                .into_any_element()
        };

        let body = if !expanded {
            message("Interactive view · collapsed".to_string())
        } else if let Some(err) = error {
            message(format!("The app view could not load: {err}"))
        } else if loading || page.is_none() {
            message("Loading app…".to_string())
        } else {
            #[cfg(target_os = "macos")]
            {
                let page = page.unwrap_or_default();
                match ensure_host(
                    &self.row,
                    &self.artifact.server_id,
                    &page,
                    &nonce,
                    self.on_wheel.clone(),
                    window,
                    cx,
                ) {
                    Some(host) => {
                        let guarded = host.clone();
                        let paint_host = host.clone();
                        let _ = window.use_keyed_state(
                            ElementId::Name(format!("mcp-app-host-guard-{}", self.row).into()),
                            cx,
                            move |_, _| HostGuard(guarded),
                        );
                        div()
                            .w_full()
                            .h(px(frame_height))
                            .relative()
                            .child(
                                canvas(
                                    move |bounds, window, _| {
                                        let visible = window.content_mask().bounds;
                                        host.sync_bounds_clipped(
                                            bounds,
                                            visible,
                                            window.scale_factor(),
                                        );
                                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                                    },
                                    move |bounds, _hitbox, window, _| {
                                        let paint_host = paint_host.clone();
                                        window.on_mouse_event(
                                            move |event: &MouseDownEvent, phase, _, _| {
                                                if phase == DispatchPhase::Capture
                                                    && !bounds.contains(&event.position)
                                                    && paint_host.native_focus_within()
                                                {
                                                    paint_host.focus_parent();
                                                }
                                            },
                                        );
                                    },
                                )
                                .absolute()
                                .size_full(),
                            )
                            .into_any_element()
                    }
                    None => message("Could not start webview.".to_string()),
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (window, frame_height, page, nonce, &self.on_wheel);
                message("MCP App views show inline on macOS only.".to_string())
            }
        };

        div()
            .w_full()
            .my(px(6.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
    }
}
