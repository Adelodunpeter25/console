//! Inline HTML render card for `render` tool results.
//!
//! Collapsed state shows the snapshot PNG (when present) or a compact titled
//! banner; expanding mounts a sandboxed `WebviewHost` pointed at
//! `/api/fs/file/html`. Non-macOS platforms degrade cleanly to snapshot +
//! open-in-browser.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex};

use console_core::{ConsoleClient, HtmlArtifact};
use gpui::{
    App, DispatchPhase, ElementId, HitboxBehavior, ImageFormat, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ObjectFit, ParentElement, RenderOnce, Styled, Window, canvas, div,
    img, prelude::*, px,
};

use crate::browser::host::{HostCallbacks, HostContent, SystemWebviewHost as WebviewHost};
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

static CLIENT: LazyLock<Mutex<Option<ConsoleClient>>> = LazyLock::new(|| Mutex::new(None));
static SESSION_CLIENTS: LazyLock<Mutex<HashMap<String, ConsoleClient>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Wire the session's `ConsoleClient` so `HtmlCard` can build authenticated
/// `/api/fs/file/html` URLs.
pub fn set_html_render_client(client: &ConsoleClient) {
    if let Ok(mut slot) = CLIENT.lock() {
        *slot = Some(client.clone());
    }
}

/// Point one chat's HTML page fetches at the server it lives on. Without this,
/// a webview loading the page would use the settings-selected client and get a
/// 401 when the chat lives on another server.
pub fn set_session_html_client(session_id: &str, client: &ConsoleClient) {
    if let Ok(mut map) = SESSION_CLIENTS.lock() {
        map.insert(session_id.to_string(), client.clone());
    }
}

/// Forget the server bound to a chat that no longer exists.
pub fn clear_session_html_client(session_id: &str) {
    if let Ok(mut map) = SESSION_CLIENTS.lock() {
        map.remove(session_id);
    }
}

/// The chat's own server client, or the shared one when the chat has none.
pub(crate) fn client_for_session(session_id: Option<&str>) -> Option<ConsoleClient> {
    session_id
        .and_then(|id| SESSION_CLIENTS.lock().ok()?.get(id).cloned())
        .or_else(|| CLIENT.lock().ok()?.clone())
}

/// Build the authenticated `/api/fs/file/html` URL for `path` if a client is wired.
/// `session_id` selects the chat's own server; `None` uses the shared client.
/// `card_viewport` serves the page as a scaled fixed 1280×800 viewport for the
/// chat card; the full-page tab omits it and lets the page use the whole webview.
pub async fn resolve_html_url_for_session(
    path: &str,
    session_id: Option<&str>,
    is_dark: bool,
    card_viewport: bool,
) -> Option<String> {
    let client = session_id
        .and_then(|id| SESSION_CLIENTS.lock().ok()?.get(id).cloned())
        .or_else(|| CLIENT.lock().ok()?.clone())?;
    let token = client.transport().auth_token().await;
    let theme = if is_dark { "dark" } else { "light" };
    let mut url = client.fs.html_url(path, theme, token.as_deref()).await;
    if card_viewport {
        url.push_str("&viewport=card");
    }
    Some(url)
}

/// Build the URL with the shared client (used by workspace tabs with no chat).
pub async fn resolve_html_url(path: &str, is_dark: bool) -> Option<String> {
    resolve_html_url_for_session(path, None, is_dark, false).await
}

/// Authenticated `/api/fs/file/media` URL for an inline chat player, bound to
/// the server that owns `session_id` when known. Webviews cannot attach the
/// bearer header, so the token travels in the query string.
pub async fn resolve_media_url_for_session(path: &str, session_id: Option<&str>) -> Option<String> {
    let client = session_id
        .and_then(|id| SESSION_CLIENTS.lock().ok()?.get(id).cloned())
        .or_else(|| CLIENT.lock().ok()?.clone())?;
    let token = client.transport().auth_token().await;
    let mut url = client.fs.media_url(path, token.as_deref()).await;
    if path
        .rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        url = url.replace("/api/fs/file/media?", "/api/fs/file/pdf-page?");
    }
    url.starts_with("http").then_some(url)
}

#[derive(Default)]
struct CardState {
    expanded: bool,
    /// Set once the card has chosen its starting state, so a re-render never
    /// reopens a card the user collapsed.
    decided: bool,
    measured_height: Option<f32>,
    url: Option<String>,
    url_loading: bool,
    page_loading: bool,
    nav_error: bool,
}

static CARDS: LazyLock<Mutex<HashMap<String, CardState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Called when a chat tab is closed. Its cards return to collapsed and their
/// native surfaces are released, so reopening the chat starts collapsed.
pub fn reset_session_cards(session_id: &str) {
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

#[cfg(target_os = "macos")]
thread_local! {
    static HOSTS: RefCell<HashMap<String, Rc<WebviewHost>>> = RefCell::new(HashMap::new());
}

fn ensure_url(
    row: &str,
    session_id: Option<&str>,
    path: &str,
    is_dark: bool,
    cx: &mut App,
) -> Option<String> {
    let mut map = CARDS.lock().ok()?;
    let entry = map.entry(row.to_string()).or_default();
    if let Some(url) = &entry.url {
        return Some(url.clone());
    }
    if entry.url_loading {
        return None;
    }
    entry.url_loading = true;
    drop(map);

    let row_key = row.to_string();
    let path_owned = path.to_string();
    let session_owned = session_id.map(str::to_owned);
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _ = tx.send(
            resolve_html_url_for_session(&path_owned, session_owned.as_deref(), is_dark, true).await,
        );
    });
    cx.spawn(async move |cx| {
        let url = rx.await.ok().flatten();
        cx.update(|cx| {
            if let Ok(mut map) = CARDS.lock() {
                let entry = map.entry(row_key).or_default();
                entry.url_loading = false;
                entry.url = url;
            }
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

/// Hides the native webview when its card stops rendering (tab closed, chat
/// switched). A native view outlives GPUI's element tree, so nothing else
/// would take it off screen.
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
    url: &str,
    on_wheel: Option<WheelHandler>,
    on_remeasure: Option<Rc<dyn Fn()>>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Rc<WebviewHost>> {
    if let Some(existing) = HOSTS.with(|h| h.borrow().get(row).cloned()) {
        return Some(existing);
    }
    let base_page = url.split('#').next().unwrap_or(url).to_string();
    let row_key = row.to_string();
    let ipc_key = row_key.clone();
    let on_start_key = row_key.clone();
    let on_finish_key = row_key.clone();
    let on_error_key = row_key.clone();
    let nav_cx = cx.to_async();
    let ipc_cx = cx.to_async();
    let win_cx = cx.to_async();
    let wheel_cx = cx.to_async();
    let content = HostContent {
        user_agent: None,
        initialization_script: Some(
            "document.addEventListener('DOMContentLoaded',function(){var s=document.createElement('style');s.textContent='html,body{overflow:hidden!important}';document.head.appendChild(s);});document.addEventListener('wheel',function(e){if(e.ctrlKey)return;window.ipc.postMessage(JSON.stringify({method:'console/wheel',params:{dy:e.deltaMode===1?e.deltaY*16:e.deltaY}}));e.preventDefault();},{passive:false});".to_string(),
        ),
        html: None,
        allow_navigation: Some(Box::new(move |target| {
            let target_base = target.split('#').next().unwrap_or(&target);
            if target_base == base_page {
                return true;
            }
            if target.starts_with("http://") || target.starts_with("https://") {
                let _ = nav_cx.update(|cx| cx.open_url(&target));
            }
            false
        })),
        on_ipc: Some(Box::new(move |body| {
            let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) else {
                return;
            };
            let method = val.get("method").and_then(|m| m.as_str()).unwrap_or("");
            match method {
                "console/size-changed" => {
                    if let Some(h) = val
                        .get("params")
                        .and_then(|p| p.get("height"))
                        .and_then(|h| h.as_f64())
                    {
                        let clamped = (h as f32).clamp(80.0, 4000.0);
                        let mut changed = false;
                        if let Ok(mut map) = CARDS.lock()
                            && let Some(entry) = map.get_mut(&ipc_key)
                            && entry.measured_height != Some(clamped)
                        {
                            entry.measured_height = Some(clamped);
                            changed = true;
                        }
                        // The webview reports its real size after the row was
                        // laid out; without a remeasure the list keeps the
                        // stale row height and cannot scroll to the header.
                        if changed {
                            if let Some(remeasure) = &on_remeasure {
                                remeasure();
                            }
                            let _ = ipc_cx.update(|cx| cx.refresh_windows());
                        }
                    }
                }
                "console/wheel" => {
                    if let (Some(handler), Some(dy)) = (
                        &on_wheel,
                        val.get("params")
                            .and_then(|p| p.get("dy"))
                            .and_then(|d| d.as_f64()),
                    ) {
                        let handler = handler.clone();
                        let dy = dy as f32;
                        let _ = wheel_cx.update(|cx| {
                            handler(dy);
                            cx.refresh_windows();
                        });
                    }
                }
                "console/open-link" => {
                    if let Some(link) = val
                        .get("params")
                        .and_then(|p| p.get("url"))
                        .and_then(|u| u.as_str())
                    {
                        let link = link.to_string();
                        let _ = ipc_cx.update(|cx| cx.open_url(&link));
                    }
                }
                _ => {}
            }
        })),
        on_title: None,
        on_new_window_url: Some(Box::new(move |target| {
            if target.starts_with("http://") || target.starts_with("https://") {
                let _ = win_cx.update(|cx| cx.open_url(&target));
            }
        })),
    };
    let start_cx = cx.to_async();
    let finish_cx = cx.to_async();
    let error_cx = cx.to_async();
    let callbacks = HostCallbacks {
        on_responder_change: Box::new(|_| {}),
        on_nav_start: Box::new(move || {
            if let Ok(mut map) = CARDS.lock()
                && let Some(entry) = map.get_mut(&on_start_key)
            {
                entry.page_loading = true;
                entry.nav_error = false;
            }
            let _ = start_cx.update(|cx| cx.refresh_windows());
        }),
        on_nav_finish: Box::new(move || {
            if let Ok(mut map) = CARDS.lock()
                && let Some(entry) = map.get_mut(&on_finish_key)
            {
                entry.page_loading = false;
                entry.nav_error = false;
            }
            let _ = finish_cx.update(|cx| cx.refresh_windows());
        }),
        on_nav_error: Box::new(move |_| {
            if let Ok(mut map) = CARDS.lock()
                && let Some(entry) = map.get_mut(&on_error_key)
            {
                entry.page_loading = false;
                entry.nav_error = true;
            }
            let _ = error_cx.update(|cx| cx.refresh_windows());
        }),
    };
    if let Ok(mut map) = CARDS.lock()
        && let Some(entry) = map.get_mut(&row_key)
    {
        entry.page_loading = true;
    }
    let host = WebviewHost::create(window, content, callbacks).ok()?;
    host.load_url(url);
    let rc = Rc::new(host);
    HOSTS.with(|h| h.borrow_mut().insert(row.to_string(), rc.clone()));
    Some(rc)
}

/// Browser handler takes the page path and the chat session that owns it.
pub type HtmlBrowserHandler = Rc<dyn Fn(String, Option<String>, &mut Window, &mut App)>;

/// One inline card for a `render` tool result.
#[derive(IntoElement)]
pub struct HtmlCard {
    row: String,
    session_id: Option<String>,
    artifact: HtmlArtifact,
    on_open_browser: Option<HtmlBrowserHandler>,
    on_wheel: Option<WheelHandler>,
    /// Called after the expand state toggles so the transcript can remeasure
    /// the row: without it the list keeps the collapsed height and cannot
    /// scroll to the header once the card grows past the viewport.
    on_remeasure: Option<Rc<dyn Fn()>>,
    live: bool,
}

/// Receives vertical wheel deltas the page could not use, in pixels (positive scrolls down).
pub type WheelHandler = Rc<dyn Fn(f32)>;

impl HtmlCard {
    pub fn new(row: impl Into<String>, session_id: Option<String>, artifact: HtmlArtifact) -> Self {
        Self {
            row: row.into(),
            session_id,
            artifact,
            on_open_browser: None,
            on_wheel: None,
            on_remeasure: None,
            live: false,
        }
    }

    pub fn on_open_browser(mut self, handler: Option<HtmlBrowserHandler>) -> Self {
        self.on_open_browser = handler;
        self
    }

    pub fn on_remeasure(mut self, handler: Option<Rc<dyn Fn()>>) -> Self {
        self.on_remeasure = handler;
        self
    }

    /// A result that arrives while its run is streaming opens itself.
    pub fn live(mut self, live: bool) -> Self {
        self.live = live;
        self
    }

    pub fn on_wheel(mut self, handler: Option<WheelHandler>) -> Self {
        self.on_wheel = handler;
        self
    }
}

impl RenderOnce for HtmlCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        // A render that arrives during a live run opens itself once; anything
        // loaded from history starts collapsed, like on mobile.
        let expanded = CARDS
            .lock()
            .ok()
            .map(|mut m| {
                let entry = m.entry(self.row.clone()).or_default();
                if !entry.decided {
                    entry.decided = true;
                    entry.expanded = self.live;
                }
                entry.expanded
            })
            .unwrap_or(false);
        // Resolve the auth URL up front (cheap) so the first Expand click can
        // mount the native surface in one pass. The surface itself stays unmounted
        // until the card is actually expanded.
        let url = ensure_url(
            &self.row,
            self.session_id.as_deref(),
            &self.artifact.path,
            theme.is_dark,
            cx,
        );
        let (measured_height, page_loading, nav_error) = CARDS
            .lock()
            .ok()
            .and_then(|m| {
                m.get(&self.row)
                    .map(|s| (s.measured_height, s.page_loading, s.nav_error))
            })
            .unwrap_or((None, false, false));

        let display_title = if self.artifact.title.trim().is_empty() {
            std::path::Path::new(&self.artifact.path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("HTML page")
                .to_string()
        } else {
            self.artifact.title.clone()
        };

        let frame_height = measured_height.unwrap_or_else(|| {
            if self.artifact.height > 0 {
                (self.artifact.height as f32).clamp(80.0, 2000.0)
            } else {
                420.0
            }
        });

        let row_toggle = self.row.clone();
        let on_open_browser = self.on_open_browser.clone();
        let on_remeasure = self.on_remeasure.clone();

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
                    .child(app_icon(IconName::Artifact, 15.0, theme.accent))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .truncate()
                            .child(display_title),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when(cfg!(target_os = "macos"), |el| {
                        el.child(
                            div()
                                .id(ElementId::Name(format!("html-toggle-{}", self.row).into()))
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .hover(|s| s.bg(theme.overlay))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_secondary)
                                .child(if expanded { "Collapse" } else { "Expand" })
                                .on_mouse_down(MouseButton::Left, {
                                    let focus_key = row_toggle.clone();
                                    move |_, _window, cx| {
                                        // The native surface can hold first responder and
                                        // swallow the first click on this GPUI button.
                                        #[cfg(target_os = "macos")]
                                        HOSTS.with(|h| {
                                            if let Some(host) = h.borrow().get(&focus_key)
                                                && host.native_focus_within()
                                            {
                                                host.focus_parent();
                                            }
                                        });
                                        if let Ok(mut map) = CARDS.lock() {
                                            let entry = map.entry(focus_key.clone()).or_default();
                                            entry.expanded = !entry.expanded;
                                            entry.decided = true;
                                            #[cfg(target_os = "macos")]
                                            if !entry.expanded {
                                                HOSTS.with(|h| {
                                                    if let Some(host) = h.borrow().get(&focus_key) {
                                                        host.set_visible(false);
                                                    }
                                                });
                                            }
                                        }
                                        if let Some(remeasure) = &on_remeasure {
                                            remeasure();
                                        }
                                        cx.refresh_windows();
                                    }
                                }),
                        )
                    })
                    .when_some(on_open_browser, |el, handler| {
                        el.child(
                            div()
                                .id(ElementId::Name(format!("html-tab-{}", self.row).into()))
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .hover(|s| s.bg(theme.overlay))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_secondary)
                                .child("Open full page")
                                .on_mouse_down(MouseButton::Left, {
                                    let path = self.artifact.path.clone();
                                    let sid = self.session_id.clone();
                                    move |_, window, cx| {
                                        handler(path.clone(), sid.clone(), window, cx);
                                    }
                                }),
                        )
                    }),
            );

        let body = if expanded {
            #[cfg(target_os = "macos")]
            {
                if let Some(u) = &url {
                    if let Some(host) = ensure_host(
                        &self.row,
                        u,
                        self.on_wheel.clone(),
                        self.on_remeasure.clone(),
                        window,
                        cx,
                    )
                    {
                        let guarded = host.clone();
                        let paint_host = host.clone();
                        let _ = window.use_keyed_state(
                            ElementId::Name(format!("html-host-guard-{}", self.row).into()),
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
                                        // The webview keeps the first responder after a
                                        // click elsewhere unless we take it back.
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
                    } else {
                        div()
                            .p(px(14.0))
                            .text_size(px(12.5))
                            .text_color(theme.text_tertiary)
                            .child("Could not start webview.")
                            .into_any_element()
                    }
                } else {
                    div()
                        .p(px(14.0))
                        .text_size(px(12.5))
                        .text_color(theme.text_tertiary)
                        .child("Loading page…")
                        .into_any_element()
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (window, frame_height);
                div()
                    .p(px(14.0))
                    .text_size(px(12.5))
                    .text_color(theme.text_tertiary)
                    .child("Inline webview is macOS-only; use External to open in your browser.")
                    .into_any_element()
            }
        } else if let Some(bytes) = self.artifact.snapshot {
            let image = Arc::new(gpui::Image::from_bytes(ImageFormat::Png, bytes));
            div()
                .w_full()
                .max_h(px(280.0))
                .overflow_hidden()
                .child(
                    img(image)
                        .w_full()
                        .max_h(px(280.0))
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element()
        } else {
            div()
                .px(px(12.0))
                .py(px(12.0))
                .text_size(px(12.5))
                .text_color(theme.text_secondary)
                .child("HTML page · collapsed")
                .into_any_element()
        };

        let mut body = body;
        if expanded && url.is_some() && (page_loading || nav_error) {
            body = div()
                .w_full()
                .h(px(frame_height))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .bg(theme.surface)
                .text_size(px(12.5))
                .text_color(theme.text_tertiary)
                .child(if nav_error {
                    "Page failed to load."
                } else {
                    "Loading page…"
                })
                .into_any_element();
        }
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
