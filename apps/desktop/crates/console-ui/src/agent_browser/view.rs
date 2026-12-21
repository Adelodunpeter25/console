//! Agent browser viewer: GPUI chrome around a child webview showing the
//! server-side agent tab's live JPEG stream (/api/sessions/:id/browser/player).
//! Read-only: the page only ever displays frames.

use std::rc::Rc;

use console_core::{AgentBrowserTab, ConsoleClient};
use gpui::{
    AnyElement, App, Context, FocusHandle, Focusable, HitboxBehavior, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Window, canvas, div,
    prelude::FluentBuilder, px,
};

use crate::browser::host::{HostCallbacks, HostContent, SystemWebviewHost as WebviewHost};
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

#[derive(Clone)]
struct Deferred {
    executor: gpui::ForegroundExecutor,
    cx: gpui::AsyncApp,
    view: gpui::WeakEntity<AgentBrowserViewer>,
}

impl Deferred {
    fn update(
        &self,
        f: impl FnOnce(&mut AgentBrowserViewer, &mut Context<AgentBrowserViewer>) + 'static,
    ) {
        let mut cx = self.cx.clone();
        let view = self.view.clone();
        self.executor
            .spawn(async move {
                let _ = view.update(&mut cx, f);
            })
            .detach();
    }
}

pub struct AgentBrowserViewer {
    focus_handle: FocusHandle,
    client: ConsoleClient,
    session_id: String,
    tab_id: Option<String>,
    tabs: Vec<AgentBrowserTab>,
    picked_tab_id: Option<String>,
    host: Option<Rc<WebviewHost>>,
    host_error: Option<String>,
    base_url: Option<String>,
    auth_token: Option<String>,
    loaded_player_url: Option<String>,
    stream_status: Option<String>,
    was_natively_focused: bool,
    last_window_focus: Option<FocusHandle>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl AgentBrowserViewer {
    pub fn new(
        client: ConsoleClient,
        session_id: String,
        tab_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            focus_handle: cx.focus_handle(),
            client,
            session_id,
            tab_id: tab_id.clone(),
            tabs: Vec::new(),
            picked_tab_id: tab_id,
            host: None,
            host_error: None,
            base_url: None,
            auth_token: None,
            loaded_player_url: None,
            stream_status: None,
            was_natively_focused: false,
            last_window_focus: None,
            _subscriptions: Vec::new(),
        };
        this.build_webview(window, cx);
        let weak = cx.entity().downgrade();
        let focus_out = window.on_focus_out(&this.focus_handle, cx, move |_, window, cx| {
            let focused_elsewhere = window.is_window_active() && window.focused(cx).is_some();
            let _ = weak.update(cx, |this, cx| {
                if focused_elsewhere {
                    this.reclaim_native_keyboard(cx);
                }
            });
        });
        this._subscriptions.push(focus_out);
        this.connect(cx);
        this
    }

    #[cfg(target_os = "macos")]
    fn build_webview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let deferred = Deferred {
            executor: cx.foreground_executor().clone(),
            cx: cx.to_async(),
            view: cx.entity().downgrade(),
        };
        let on_ipc = deferred;
        let content = HostContent {
            user_agent: None,
            initialization_script: None,
            html: None,
            allow_navigation: None,
            on_ipc: Some(Box::new(move |body| {
                on_ipc.update(move |this, cx| this.player_event(body, cx));
            })),
            on_title: None,
            on_new_window_url: None,
        };
        let callbacks = HostCallbacks {
            on_responder_change: Box::new(|_| {}),
            on_nav_start: Box::new(|| {}),
            on_nav_finish: Box::new(|| {}),
            on_nav_error: Box::new(|_| {}),
        };
        match WebviewHost::create(window, content, callbacks) {
            Ok(host) => {
                self.host = Some(Rc::new(host));
            }
            Err(error) => {
                self.host_error = Some(error);
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn build_webview(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.host_error = Some("Live browser preview is currently supported on macOS.".to_string());
    }

    pub fn set_client(&mut self, client: ConsoleClient) {
        self.client = client;
    }

    pub fn set_tab(&mut self, tab_id: Option<String>) {
        self.tab_id = tab_id;
        self.loaded_player_url = None;
        self.connect_current();
    }

    /// Feed the chat's current agent tabs (from the app, refreshed on the
    /// server's browser_tabs push). Resolves which tab to show: the user's
    /// pick while it still exists, else the server's active tab, else the
    /// first — so a closed watched tab falls over instead of streaming
    /// retries forever, and an empty list shows the empty state.
    pub fn set_tabs(&mut self, tabs: Vec<AgentBrowserTab>, cx: &mut Context<Self>) {
        self.tabs = tabs;
        let resolved = self.resolved_tab_id();
        if resolved != self.tab_id {
            self.tab_id = resolved;
            self.loaded_player_url = None;
            self.stream_status = None;
            self.connect_current();
        }
        cx.notify();
    }

    fn resolved_tab_id(&self) -> Option<String> {
        if let Some(picked) = &self.picked_tab_id
            && self.tabs.iter().any(|t| &t.id == picked)
        {
            return Some(picked.clone());
        }
        self.tabs
            .iter()
            .find(|t| t.active)
            .or_else(|| self.tabs.first())
            .map(|t| t.id.clone())
    }

    fn pick_tab(&mut self, tab_id: String, cx: &mut Context<Self>) {
        self.picked_tab_id = Some(tab_id.clone());
        if self.tab_id.as_deref() != Some(tab_id.as_str()) {
            self.tab_id = Some(tab_id);
            self.loaded_player_url = None;
            self.stream_status = None;
            self.connect_current();
        }
        cx.notify();
    }

    fn resolved_title(&self) -> Option<String> {
        let id = self.tab_id.as_deref()?;
        self.tabs
            .iter()
            .find(|t| t.id == id)
            .map(|t| {
                if t.title.trim().is_empty() {
                    t.url.clone()
                } else {
                    t.title.clone()
                }
            })
            .filter(|s| !s.trim().is_empty())
    }

    fn render_tab_switcher(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.tabs.is_empty() {
            return div().into_any_element();
        }
        let mut row = div()
            .id("agent-browser-tabs")
            .flex_none()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .py(px(6.0))
            .bg(theme.surface)
            .border_b_1()
            .border_color(theme.border);
        for tab in &self.tabs {
            let is_current = self.tab_id.as_deref() == Some(tab.id.as_str());
            let label = if tab.title.trim().is_empty() {
                tab.url.clone()
            } else {
                tab.title.clone()
            };
            let label = if label.is_empty() {
                tab.id.clone()
            } else {
                label
            };
            let chip_id = tab.id.clone();
            row = row.child(
                div()
                    .id(gpui::ElementId::Name(chip_id.clone().into()))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(if is_current {
                        theme.raised.blend(theme.overlay_strong)
                    } else {
                        theme.raised
                    })
                    .hover(|style| style.bg(theme.raised.blend(theme.overlay_strong)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pick_tab(chip_id.clone(), cx);
                    }))
                    .child(app_icon(
                        IconName::Globe,
                        11.0,
                        if is_current {
                            theme.accent
                        } else {
                            theme.text_tertiary
                        },
                    ))
                    .child(
                        div()
                            .max_w(px(180.0))
                            .truncate()
                            .text_size(px(11.0))
                            .child(label),
                    ),
            );
        }
        row.into_any_element()
    }

    pub fn connect(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let view = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let base_url = client.base_url().await;
            let auth_token = client.transport().auth_token().await;
            cx.update(|cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, cx| {
                        let trimmed = base_url.trim_end_matches('/').to_string();
                        this.base_url = (!trimmed.is_empty()).then_some(trimmed);
                        this.auth_token = auth_token;
                        this.start_stream(cx);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn connect_current(&mut self) {
        if self.base_url.is_some() {
            self.start_stream_logical();
        }
    }

    fn start_stream(&mut self, _cx: &mut Context<Self>) {
        self.start_stream_logical();
    }

    fn start_stream_logical(&mut self) {
        let Some(host) = self.host.clone() else {
            return;
        };
        let Some(base) = self.base_url.clone() else {
            self.stream_status = Some("not connected".to_string());
            return;
        };
        let mut params = Vec::new();
        if let Some(token) = self.auth_token.as_deref().filter(|t| !t.is_empty()) {
            params.push(format!("token={}", urlencoding_component(token)));
        }
        if let Some(tab) = self.tab_id.as_deref().filter(|t| !t.is_empty()) {
            params.push(format!("tab={}", urlencoding_component(tab)));
        }
        let qs = if params.is_empty() {
            String::new()
        } else {
            format!("?{}", params.join("&"))
        };
        let player_url = format!(
            "{base}/api/sessions/{}/browser/player{qs}",
            urlencoding_component(&self.session_id)
        );
        host.set_visible(true);
        if self.loaded_player_url.as_deref() != Some(player_url.as_str()) {
            self.loaded_player_url = Some(player_url.clone());
            host.load_url(&player_url);
        }
        self.stream_status = Some("connecting".to_string());
    }

    fn player_event(&mut self, body: String, cx: &mut Context<Self>) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) else {
            return;
        };
        if value.get("type").and_then(|t| t.as_str()) == Some("status") {
            self.stream_status = value
                .get("status")
                .and_then(|s| s.as_str())
                .map(|s| s.to_string());
            cx.notify();
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = self.host.take() {
            host.evaluate_script("window.__consoleBrowser && window.__consoleBrowser.stop()");
            host.focus_parent();
            host.set_visible(false);
            cx.defer(move |_cx| drop(host));
        }
        self.stream_status = None;
        cx.notify();
    }

    pub fn sync_native_state(&mut self, surface_visible: bool, cx: &mut Context<Self>) {
        let Some(host) = self.host.clone() else {
            return;
        };
        if !surface_visible {
            self.reclaim_native_keyboard(cx);
        }
        host.set_visible(surface_visible);
    }

    pub fn reclaim_native_keyboard(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = self.host.clone() {
            cx.foreground_executor()
                .spawn(async move {
                    host.focus_parent();
                })
                .detach();
        }
    }

    pub fn reconcile_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = &self.host else {
            return;
        };
        let natively_focused = host.native_focus_within();
        let native_became_focused = natively_focused && !self.was_natively_focused;
        let window_focus = window.focused(cx);
        let window_focus_changed = window.focused(cx) != self.last_window_focus;
        let viewer_focused = self.focus_handle.is_focused(window);
        if window_focus_changed
            && window_focus.is_some()
            && !viewer_focused
            && (natively_focused || self.was_natively_focused)
        {
            self.reclaim_native_keyboard(cx);
        } else if native_became_focused && !window_focus_changed && !viewer_focused {
            window.focus(&self.focus_handle, cx);
        }
        self.was_natively_focused = natively_focused;
        self.last_window_focus = window_focus;
    }

    fn render_video_area(&self, theme: Theme) -> AnyElement {
        let host = self.host.clone();
        let host_error = self.host_error.clone();
        let waiting = self.stream_status.as_deref() != Some("streaming");
        let status_text = match self.stream_status.as_deref() {
            Some("connecting") => "Connecting to browser…",
            Some("disconnected") => "Browser stream disconnected. Retrying…",
            Some("error") => "Browser stream error",
            _ => "Waiting for browser…",
        };
        if self.tabs.is_empty() && self.host_error.is_none() {
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .bg(theme.canvas)
                .child(app_icon(IconName::Globe, 28.0, theme.text_tertiary))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_tertiary)
                        .child("No browser tab is open in this chat yet."),
                )
                .into_any_element();
        }
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .bg(theme.canvas)
            .child(
                canvas(
                    move |bounds, window, _| {
                        if let Some(host) = &host {
                            host.sync_bounds(bounds, window.scale_factor());
                        }
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |_, _hitbox, _window, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when_some(host_error.clone(), |el, err| {
                el.child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .bg(theme.canvas)
                        .child(app_icon(IconName::Globe, 28.0, theme.text_tertiary))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_tertiary)
                                .child(err),
                        ),
                )
            })
            .when(waiting && host_error.is_none(), |el| {
                el.child(
                    div()
                        .absolute()
                        .left(px(12.0))
                        .bottom(px(12.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(theme.surface.opacity(0.85))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_secondary)
                                .child(status_text),
                        ),
                )
            })
            .into_any_element()
    }
}

impl Focusable for AgentBrowserViewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AgentBrowserViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        self.reconcile_focus(window, cx);
        div()
            .id("agent-browser-viewer")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.surface)
            .child(self.render_tab_switcher(theme, cx))
            .child(self.render_video_area(theme))
    }
}

fn urlencoding_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
