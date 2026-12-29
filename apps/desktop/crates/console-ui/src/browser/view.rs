//! Native browser view component for GPUI right panel / inspector.
//!
//! Features:
//! - Full-featured navigation toolbar with back, forward, reload/stop, security indicator,
//!   single-line address bar with live progress indicator, and external browser launcher.
//! - Safari-style omnibox input resolution with automatic localhost/IP detection.
//! - Two-way focus reconciliation between native platform responder chain and GPUI focus tree.
//! - Geometry synchronization via layout canvas with sub-pixel edge snapping.
//! - Overlay protection with snapshot freezing when menus or command palettes open.
//! - Start page with instant localhost dev server launchers (3000, 5173, 8080).
//! - Keyboard actions for address focus (⌘L), navigation (⌘[/⌘]), reload (⌘R), and devtools.

use base64::Engine as _;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, Div, ElementId, Entity, FocusHandle, Focusable, HitboxBehavior,
    IntoElement, MouseButton, ParentElement, Render, SharedString, Stateful, Styled, Subscription,
    Window, canvas, div, img, prelude::*, px,
};

use super::actions::*;
use super::address::{
    AddressTarget, default_browser_title, display_url, is_secure_url, local_url_port,
    resolve_address, search_url, url_host,
};
use super::agent_script::cap_result;
use super::host::{
    BrowserHost, HostCallbacks, HostContent, NativeNavigationError, NavigationErrorCategory,
    SystemWebviewHost,
};
use super::inspector::{BrowserElementInspection, INSPECTOR_SCRIPT, InspectorIpcMessage};
use super::route::BrowserRoute;
use crate::common::input::{ComposerEvent, ComposerInput};
use crate::primitives::tooltip::Tooltip;
use crate::primitives::{
    ContextMenuHandle, IconName, MenuAlign, MenuItem, app_icon, dropdown_menu,
};
use crate::theme::Theme;

const TOOLBAR_HEIGHT: f32 = 42.0;
const SUGGESTION_LIMIT: usize = 10;

fn invalid_address_error() -> NativeNavigationError {
    // NSURLErrorBadURL
    NativeNavigationError::new(
        -1000,
        "NSURLErrorDomain".to_string(),
        "This address is not valid.".to_string(),
    )
}

/// A script/driver result plus the live page identity at completion. The
/// committed tab URL lags behind `pushState` routes, so callers should prefer
/// `url`/`title` from here when they are present.
pub struct ScriptOutcome {
    pub value: Result<String, String>,
    pub url: Option<String>,
    pub title: Option<String>,
}

#[cfg(target_os = "macos")]
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) \
     AppleWebKit/537.36 (KHTML, like Gecko) Chrome/153.0.0.0 Safari/537.36";

#[derive(Clone)]
#[cfg(target_os = "macos")]
struct Deferred {
    executor: gpui::ForegroundExecutor,
    cx: gpui::AsyncApp,
    view: gpui::WeakEntity<BrowserView>,
}

#[cfg(target_os = "macos")]
impl Deferred {
    fn update(&self, f: impl FnOnce(&mut BrowserView, &mut Context<BrowserView>) + 'static) {
        let mut cx = self.cx.clone();
        let view = self.view.clone();
        self.executor
            .spawn(async move {
                let _ = view.update(&mut cx, f);
            })
            .detach();
    }
}

pub struct BrowserView {
    route_menu: ContextMenuHandle,
    focus_handle: FocusHandle,
    address: Entity<ComposerInput>,
    host: Option<Rc<BrowserHost>>,
    host_error: Option<String>,
    navigation_error: Option<NativeNavigationError>,
    navigation_requested: bool,
    current_url: Option<String>,
    page_title: Option<String>,
    loading: bool,
    can_go_back: bool,
    can_go_forward: bool,
    address_dirty: bool,
    /// Whether the address input currently holds keyboard focus, tracked so
    /// the render can show the history suggestions under the omnibox.
    address_focused: bool,
    /// Suggestion highlighted with the arrow keys; `None` means the typed text.
    suggestion_index: Option<usize>,
    was_natively_focused: bool,
    last_window_focus: Option<FocusHandle>,
    /// Whether this view's tab is the visible one in its pane, as last pushed
    /// by the owner via `sync_native_state`. Every show/hide decision goes
    /// through it, so a navigation or load event on an inactive tab can never
    /// re-show the native view above other content (e.g. the chat).
    surface_visible: bool,
    inspecting: bool,
    active_inspection: Option<BrowserElementInspection>,
    /// Comment input for the annotation popover, created once at `new`.
    annotation_input: Entity<ComposerInput>,
    /// Base64 PNG of the picked element, filled asynchronously after pick.
    annotation_screenshot: Option<String>,
    /// Whether Attach sends the screenshot along. Off by default: the element's
    /// selector and HTML already identify it, and the image costs tokens on
    /// every turn it stays in history. Kept across picks.
    annotation_include_screenshot: bool,
    /// Focus the annotation input on the next render after a pick.
    annotation_focus_pending: bool,
    /// Refocus the page itself on the next render after an Attach, so the
    /// next element pick works without an extra click.
    refocus_page_pending: bool,
    /// The element screenshot failed; the popover shows this instead of
    /// silently staging a text-only annotation.
    annotation_capture_failed: bool,
    /// Last synced page-area size, for clamping the popover. Updated from
    /// the canvas in `render_page_area`.
    surface_size: std::rc::Rc<std::cell::Cell<Option<(f32, f32)>>>,
    /// Owner callback: fired with the finished annotation on Attach. Returns
    /// whether it landed on a chat composer (whose composer took keyboard
    /// focus) — true suppresses the page refocus on the next render.
    annotation_handler: Option<
        Rc<dyn Fn(console_core::BrowserElementAnnotation, &mut gpui::App) -> bool + 'static>,
    >,
    /// Owner callback: the user clicked into the page. The native view paints
    /// above the app, so the click never reaches the pane that hosts it.
    on_user_focus: Option<Rc<dyn Fn(&mut gpui::App) + 'static>>,
    /// Owner callback: a localhost page refused the connection, so the owner can
    /// forward that port from the server and reload.
    on_local_refused: Option<Rc<dyn Fn(u16, &mut gpui::App) + 'static>>,
    /// Port already tried for the address in front of the user, so a refusal
    /// after forwarding is shown instead of retried forever.
    forward_attempted: Option<u16>,
    /// Results posted back by agent-run scripts, keyed by request id.
    script_results: HashMap<String, ScriptOutcome>,
    /// Artifact tabs render without the toolbar: the whole pane is the page.
    chromeless: bool,
    _subscriptions: Vec<Subscription>,
}

/// Whether a browser tab's native view should be shown.
///
/// It is shown only when its tab is the visible one (`surface_visible`), it
/// has a page, and it is not in an error state.
pub fn should_show_native(surface_visible: bool, has_page: bool, has_error: bool) -> bool {
    surface_visible && has_page && !has_error
}

impl BrowserView {
    /// Artifact tabs render without the toolbar; set once at creation.
    pub fn set_chromeless(&mut self, chromeless: bool) {
        self.chromeless = chromeless;
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .select_all_on_focus_click()
                .placeholder("Search or enter website address (e.g. localhost:3000)")
        });

        let annotation_input =
            cx.new(|cx| ComposerInput::new(window, cx).placeholder("Add a comment for the AI..."));

        let window_handle = window.window_handle();
        let submit_subscription = cx.subscribe(
            &address,
            move |this: &mut Self, address, event: &ComposerEvent, cx| match event {
                ComposerEvent::Submit(text, _) => {
                    let picked = this
                        .suggestion_index
                        .take()
                        .and_then(|index| this.suggestions(cx).into_iter().nth(index))
                        .map(|suggestion| suggestion.url);
                    this.navigate_to_input(picked.unwrap_or_else(|| text.clone()), cx);
                    let focus = this.focus_handle.clone();
                    let _ = window_handle.update(cx, |_, window, cx| {
                        window.focus(&focus, cx);
                    });
                }
                ComposerEvent::Edited => {
                    this.suggestion_index = None;
                    let shown = this.current_url.as_deref().map(display_url).unwrap_or("");
                    this.address_dirty = address.read(cx).content() != shown;
                }
                _ => {}
            },
        );

        let annotation_subscription = cx.subscribe(
            &annotation_input,
            move |this: &mut Self, _input, event: &ComposerEvent, cx| {
                if let ComposerEvent::Submit(text, _) = event {
                    this.commit_annotation(text.clone(), cx);
                }
            },
        );
        let focus_handle = cx.focus_handle();
        let address_focus = address.read(cx).focus();
        let weak_for_focus_in = cx.entity().downgrade();
        let weak_for_focus_out = cx.entity().downgrade();
        let weak_for_window_focus_out = weak_for_focus_out.clone();

        let focus_in_address = window.on_focus_in(&address_focus, cx, {
            let view = weak_for_focus_in;
            move |_, cx| {
                let _ = view.update(cx, |this: &mut Self, cx| {
                    this.address_focused = true;
                    if this
                        .host
                        .as_ref()
                        .is_some_and(|host| host.native_focus_within())
                    {
                        this.reclaim_native_keyboard(cx);
                    }
                    cx.notify();
                });
            }
        });

        let focus_out_address = window.on_focus_out(&address_focus, cx, {
            let view = weak_for_focus_out;
            move |_, _, cx| {
                let _ = view.update(cx, |this: &mut Self, cx| {
                    this.address_focused = false;
                    // Abandoned edits must not freeze the bar on stale text.
                    this.restore_address(cx);
                });
            }
        });

        let focus_out_surface = window.on_focus_out(&focus_handle, cx, {
            let view = weak_for_window_focus_out;
            move |_, window, cx| {
                let focused_elsewhere = window.is_window_active() && window.focused(cx).is_some();
                let _ = view.update(cx, |this: &mut Self, cx| {
                    if focused_elsewhere {
                        this.reclaim_native_keyboard(cx);
                    }
                });
            }
        });

        // No native browser yet: it is created on the first navigation (see
        // `render`), so opening a tab does not spin one up just to sit on
        // about:blank. An idle tab is pure GPUI (start page) until it has a
        // URL to show.
        Self {
            focus_handle,
            address,
            route_menu: ContextMenuHandle::new(cx),
            host: None,
            host_error: None,
            navigation_error: None,
            navigation_requested: false,
            current_url: None,
            page_title: None,
            loading: false,
            can_go_back: false,
            can_go_forward: false,
            address_dirty: false,
            address_focused: false,
            suggestion_index: None,
            was_natively_focused: false,
            last_window_focus: None,
            surface_visible: false,
            inspecting: false,
            active_inspection: None,
            annotation_input,
            annotation_screenshot: None,
            annotation_include_screenshot: false,
            annotation_focus_pending: false,
            refocus_page_pending: false,
            annotation_capture_failed: false,
            surface_size: std::rc::Rc::new(std::cell::Cell::new(None)),
            annotation_handler: None,
            on_user_focus: None,
            on_local_refused: None,
            forward_attempted: None,
            script_results: HashMap::new(),
            chromeless: false,
            _subscriptions: vec![
                submit_subscription,
                annotation_subscription,
                focus_in_address,
                focus_out_address,
                focus_out_surface,
            ],
        }
    }

    #[cfg(target_os = "macos")]
    fn build_webview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let deferred = Deferred {
            executor: cx.foreground_executor().clone(),
            cx: cx.to_async(),
            view: cx.entity().downgrade(),
        };

        let on_title = deferred.clone();
        let on_new_window = deferred.clone();

        let on_responder_change: Box<dyn Fn(bool)> = {
            let executor = cx.foreground_executor().clone();
            let async_cx = cx.to_async();
            let view = cx.entity().downgrade();
            let window_handle = window.window_handle();
            Box::new(move |user_gesture| {
                let mut cx = async_cx.clone();
                let view = view.clone();
                executor
                    .spawn(async move {
                        let _ = window_handle.update(&mut cx, |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.native_responder_changed(user_gesture, window, cx);
                            });
                        });
                    })
                    .detach();
            })
        };

        let on_nav_start: Box<dyn Fn()> = {
            let deferred = deferred.clone();
            Box::new(move || {
                deferred.update(move |this, cx| {
                    this.loading = true;
                    this.navigation_error = None;
                    cx.notify();
                });
            })
        };

        let on_nav_finish: Box<dyn Fn()> = {
            let deferred = deferred.clone();
            Box::new(move || {
                deferred.update(move |this, cx| {
                    this.loading = false;
                    this.navigation_error = None;
                    // A fresh document starts with inspect mode off.
                    this.inspecting = false;
                    // Re-evaluate visibility from the owner's last sync: a load
                    // finishing on an inactive tab must not show the native view.
                    this.apply_native_visibility(cx);
                    if let Some(host) = &this.host {
                        // In-page navigations (link clicks, back/forward)
                        // bypass `navigate_to_url`, so read back the
                        // committed URL instead of echoing the stale one.
                        if let Some(url) = host.current_url() {
                            this.commit_navigated_url(url);
                        }
                    }
                    this.refresh_navigation_state();
                    this.echo_page_url(cx);
                    cx.notify();
                });
            })
        };

        let on_nav_error: Box<dyn Fn(NativeNavigationError)> = {
            let deferred = deferred.clone();
            Box::new(move |err| {
                deferred.update(move |this, cx| {
                    this.loading = false;
                    let refused = err.category == NavigationErrorCategory::ConnectionRefused;
                    this.navigation_error = Some(err);
                    if refused
                        && let Some(port) = this.current_url.as_deref().and_then(local_url_port)
                        && this.forward_attempted != Some(port)
                        && let Some(handler) = this.on_local_refused.clone()
                    {
                        this.forward_attempted = Some(port);
                        cx.defer(move |cx| handler(port, cx));
                    }
                    if let Some(host) = &this.host {
                        host.set_visible(false);
                    }
                    this.refresh_navigation_state();
                    cx.notify();
                });
            })
        };

        let on_ipc = deferred;

        let content = HostContent {
            user_agent: Some(USER_AGENT.to_owned()),
            initialization_script: Some(INSPECTOR_SCRIPT.to_owned()),
            html: None,
            allow_navigation: Some(Box::new(|_| true)),
            on_ipc: Some(Box::new(move |body| {
                on_ipc.update(move |this, cx| this.handle_ipc_message(body, cx));
            })),
            on_title: Some(Box::new(move |title| {
                on_title.update(move |this, cx| this.title_changed(title, cx));
            })),
            on_new_window_url: Some(Box::new(move |url| {
                on_new_window.update(move |this, cx| this.navigate_to_url(url, cx));
            })),
        };
        let callbacks = HostCallbacks {
            on_responder_change,
            on_nav_start,
            on_nav_finish,
            on_nav_error,
        };
        match SystemWebviewHost::create(window, content, callbacks) {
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
        self.host_error = Some("Browser preview is currently supported on macOS.".to_string());
    }

    #[cfg(target_os = "macos")]
    fn notify_user_focus(&self, cx: &mut Context<Self>) {
        if let Some(handler) = self.on_user_focus.clone() {
            cx.defer(move |cx| handler(cx));
        }
    }

    #[cfg(target_os = "macos")]
    fn native_responder_changed(
        &mut self,
        user_gesture: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let natively_focused = self
            .host
            .as_ref()
            .is_some_and(|host| host.native_focus_within());
        if natively_focused {
            if user_gesture && !self.was_natively_focused {
                self.notify_user_focus(cx);
            }
            let address_focused = self.address.read(cx).focus().is_focused(window);
            let focus_elsewhere =
                !self.focus_handle.is_focused(window) && window.focused(cx).is_some();
            // A page that grabs the responder on its own (load finishing,
            // autofocus) must not pull the keyboard off the composer.
            if !user_gesture && (address_focused || focus_elsewhere) {
                self.reclaim_native_keyboard(cx);
            } else {
                window.focus(&self.focus_handle, cx);
            }
        }
        self.was_natively_focused = natively_focused;
    }

    fn handle_ipc_message(&mut self, payload: String, cx: &mut Context<Self>) {
        if let Ok(msg) = serde_json::from_str::<InspectorIpcMessage>(&payload) {
            match msg {
                InspectorIpcMessage::ElementInspected(inspection) => {
                    let bounds = (
                        inspection.bounds.x,
                        inspection.bounds.y,
                        inspection.bounds.width,
                        inspection.bounds.height,
                    );
                    self.active_inspection = Some(inspection);
                    self.annotation_screenshot = None;
                    self.annotation_capture_failed = false;
                    self.annotation_focus_pending = true;
                    self.annotation_input.update(cx, |input, cx| {
                        input.clear(cx);
                    });
                    // Freeze hover while the popover is open (plan §8.3).
                    if let Some(host) = &self.host {
                        host.evaluate_script(
                            "if (typeof window.__consoleSetInspectPaused === 'function') { window.__consoleSetInspectPaused(true); }",
                        );
                        self.start_element_screenshot(bounds, cx);
                    }
                    self.apply_native_visibility(cx);
                    cx.notify();
                }
                InspectorIpcMessage::UrlChanged => {
                    if let Some(url) = self.host.as_ref().and_then(|host| host.current_url()) {
                        self.commit_navigated_url(url);
                        self.refresh_navigation_state();
                        self.echo_page_url(cx);
                        cx.notify();
                    }
                }
                InspectorIpcMessage::InspectCancelled => {
                    self.inspecting = false;
                    self.active_inspection = None;
                    self.annotation_screenshot = None;
                    cx.notify();
                }
                InspectorIpcMessage::ScriptResult {
                    request_id,
                    ok,
                    value,
                    error,
                    url,
                    title,
                } => {
                    if self.script_results.len() >= 64 {
                        self.script_results.clear();
                    }
                    let value = if ok {
                        Ok(cap_result(value.unwrap_or_default()))
                    } else {
                        Err(error.unwrap_or_else(|| "Script failed".to_string()))
                    };
                    self.script_results.insert(
                        request_id,
                        ScriptOutcome {
                            value,
                            url: url.filter(|u| !u.is_empty()),
                            title: title.filter(|t| !t.trim().is_empty()),
                        },
                    );
                }
            }
        }
    }

    pub fn toggle_inspect(&mut self, cx: &mut Context<Self>) {
        if !self.inspecting && !self.navigation_requested {
            return;
        }
        self.inspecting = !self.inspecting;
        if !self.inspecting {
            self.active_inspection = None;
            self.annotation_screenshot = None;
            self.annotation_focus_pending = false;
        }
        if let Some(host) = &self.host {
            let script = format!(
                "if (typeof window.__consoleSetInspectMode === 'function') {{ window.__consoleSetInspectMode({}); }}",
                self.inspecting
            );
            host.evaluate_script(&script);
        }
        cx.notify();
    }

    /// Called when the user clicks into the page, so the owner can focus the
    /// pane that holds this view.
    pub fn set_user_focus_handler(&mut self, handler: impl Fn(&mut gpui::App) + 'static) {
        self.on_user_focus = Some(Rc::new(handler));
    }

    pub fn set_local_refused_handler(&mut self, handler: impl Fn(u16, &mut gpui::App) + 'static) {
        self.on_local_refused = Some(Rc::new(handler));
    }

    pub fn set_annotation_handler(
        &mut self,
        handler: impl Fn(console_core::BrowserElementAnnotation, &mut gpui::App) -> bool + 'static,
    ) {
        self.annotation_handler = Some(Rc::new(handler));
    }

    pub fn commit_annotation(&mut self, comment: String, cx: &mut Context<Self>) {
        let Some(inspection) = self.active_inspection.take() else {
            return;
        };
        let trimmed = comment.trim().to_string();
        if trimmed.is_empty()
            || (self.annotation_include_screenshot && self.annotation_screenshot.is_none())
        {
            // The screenshot was requested but has not landed yet (or failed):
            // keep the popover open rather than staging it without the image.
            self.active_inspection = Some(inspection);
            return;
        }
        let annotation = console_core::BrowserElementAnnotation {
            id: format!("ann-{}", chrono::Utc::now().timestamp_micros()),
            session_id: None,
            url: inspection.url.clone(),
            title: Some(inspection.title.clone()),
            component_name: inspection.component_name.clone(),
            source_location: inspection.source_location.clone(),
            selector: inspection.selector.clone(),
            html_snippet: inspection.html_snippet.clone(),
            dimensions: Some(console_core::RectDimensions {
                x: inspection.bounds.x,
                y: inspection.bounds.y,
                width: inspection.bounds.width,
                height: inspection.bounds.height,
            }),
            role: inspection.role.clone(),
            accessible_name: inspection.accessible_name.clone(),
            computed_styles: inspection.computed_styles,
            user_comment: trimmed,
            screenshot_base64: self
                .annotation_include_screenshot
                .then(|| self.annotation_screenshot.clone())
                .flatten(),
        };
        self.annotation_screenshot = None;
        self.annotation_focus_pending = false;
        self.annotation_input.update(cx, |input, cx| {
            input.clear(cx);
        });
        // The handler answers whether the annotation landed on a chat
        // composer: true means keyboard focus moved there, so refocusing the
        // page would steal it straight back.
        let routed_to_chat = if let Some(handler) = &self.annotation_handler {
            handler(annotation, cx)
        } else {
            false
        };
        self.refocus_page_pending = !routed_to_chat;
        // Resume inspect so the next pick works.
        if self.inspecting
            && let Some(host) = &self.host
        {
            host.evaluate_script(
                    "if (typeof window.__consoleSetInspectPaused === 'function') { window.__consoleSetInspectPaused(false); }",
                );
        }
        cx.notify();
    }

    /// Close the popover without staging (Esc first press).
    pub fn cancel_annotation(&mut self, cx: &mut Context<Self>) {
        if self.active_inspection.is_none() {
            return;
        }
        self.active_inspection = None;
        self.annotation_screenshot = None;
        self.annotation_focus_pending = false;
        self.annotation_input.update(cx, |input, cx| {
            input.clear(cx);
        });
        if self.inspecting
            && let Some(host) = &self.host
        {
            host.evaluate_script(
                    "if (typeof window.__consoleSetInspectPaused === 'function') { window.__consoleSetInspectPaused(false); }",
                );
        }
        cx.notify();
    }

    fn start_element_screenshot(&self, bounds: (f64, f64, f64, f64), cx: &mut Context<Self>) {
        let Some(host) = self.host.clone() else {
            return;
        };
        let slot = crate::browser::host::CroppedSlot::default();
        host.take_snapshot_cropped(bounds, slot.clone());
        let view = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            for _ in 0..100 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let done = slot.lock().unwrap().is_some();
                if done {
                    let result = slot.lock().unwrap().take();
                    if matches!(result, Some(Err(_))) {
                        cx.update(|cx| {
                            let _ = view.update(cx, |this, cx| {
                                if this.active_inspection.is_some() {
                                    this.annotation_capture_failed = true;
                                    cx.notify();
                                }
                            });
                        });
                    }
                    if let Some(Ok(captured)) = result {
                        use base64::Engine as _;
                        let b64 = base64::engine::general_purpose::STANDARD.encode(&captured.png);
                        cx.update(|cx| {
                            let _ = view.update(cx, |this, cx| {
                                // Only fill the popover that asked for it.
                                if this.active_inspection.is_some() {
                                    this.annotation_screenshot = Some(b64);
                                    cx.notify();
                                }
                            });
                        });
                    }
                    break;
                }
                let still_open = cx.update(|cx| {
                    let mut flag = false;
                    let _ = view.update(cx, |this, _| {
                        flag = this.active_inspection.is_some();
                    });
                    flag
                });
                if !still_open {
                    break;
                }
            }
            cx.update(|cx| {
                let _ = view.update(cx, |this, cx| {
                    if this.active_inspection.is_some()
                        && this.annotation_screenshot.is_none()
                        && !this.annotation_capture_failed
                    {
                        this.annotation_capture_failed = true;
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    pub fn evaluate_script(&self, script: &str) {
        if let Some(host) = &self.host {
            host.evaluate_script(script);
        }
    }

    /// Remove and return the result posted for `request_id`, if it arrived.
    pub fn take_script_result(&mut self, request_id: &str) -> Option<ScriptOutcome> {
        self.script_results.remove(request_id)
    }

    pub fn active_inspection(&self) -> Option<&BrowserElementInspection> {
        self.active_inspection.as_ref()
    }

    fn title_changed(&mut self, title: String, cx: &mut Context<Self>) {
        let title = (!title.trim().is_empty()).then_some(title);
        if let (Some(actual), Some(url)) = (&title, &self.current_url) {
            super::browser_state::record_title(url, actual);
        }
        if self.page_title != title {
            self.page_title = title;
            cx.notify();
        }
        // pushState routes never fire a load-finish, but they retitle the page.
        if let Some(url) = self.host.as_ref().and_then(|host| host.current_url()) {
            self.commit_navigated_url(url);
            self.echo_page_url(cx);
        }
    }

    /// Record the webview's committed URL after a native navigation.
    /// Link clicks and back/forward bypass `navigate_to_url`, so the finish
    /// handler reads the URL back from the host through here. Empty URLs
    /// are ignored so a transient blank never clobbers the address bar.
    fn commit_navigated_url(&mut self, url: String) {
        if url.is_empty() {
            return;
        }
        if self.current_url.as_deref() != Some(url.as_str()) {
            super::browser_state::record_visit(&url, self.page_title.as_deref().unwrap_or(""));
            self.current_url = Some(url);
        }
    }

    fn refresh_navigation_state(&mut self) {
        if let Some(host) = &self.host {
            self.can_go_back = host.can_go_back();
            self.can_go_forward = host.can_go_forward();
        }
    }

    /// Tab label shown in the right sidebar tab bar.
    pub fn tab_label(&self) -> Option<String> {
        if let Some(title) = self.page_title.as_deref().filter(|t| !t.trim().is_empty()) {
            return Some(title.to_owned());
        }
        if let Some(url) = self.current_url.as_deref()
            && !url.is_empty()
        {
            return Some(default_browser_title(url));
        }
        None
    }

    pub fn current_url(&self) -> Option<&str> {
        self.current_url.as_deref()
    }

    pub fn page_title(&self) -> Option<&str> {
        self.page_title.as_deref()
    }

    /// Google favicon service URL for the current page, if a URL is loaded.
    pub fn favicon_url(&self, size: u32) -> Option<String> {
        self.current_url
            .as_deref()
            .map(|url| super::address::favicon_url(url, size))
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn can_go_back(&self) -> bool {
        self.can_go_back
    }

    pub fn can_go_forward(&self) -> bool {
        self.can_go_forward
    }

    /// Push the committed page URL into the address field unless the user is mid-edit.
    fn echo_page_url(&mut self, cx: &mut Context<Self>) {
        if self.address_dirty {
            return;
        }
        let Some(url) = self.current_url.clone() else {
            return;
        };
        let shown = display_url(&url).to_owned();
        self.address.update(cx, |address, cx| {
            if address.content() != shown {
                address.set_content(shown, cx);
            }
        });
        self.address_dirty = false;
    }

    /// Fully tear down the current native page before this browser surface is
    /// removed from the inspector. The entity may be retained elsewhere, so
    /// clearing state here is what makes reopening a fresh browser session.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        // Take the host instead of cloning it, and drop it on the next tick.
        // Destroying the native surface inline can re-enter the webview while
        // GPUI is still tearing this entity down, which has taken the app
        // window down with the tab. `about:blank` is gone too: navigating
        // during teardown fires load callbacks on a half-dead tab.
        if let Some(host) = self.host.take() {
            host.stop();
            host.set_visible(false);
            host.focus_parent();
            cx.defer(move |_cx| drop(host));
        }
        self.navigation_requested = false;
        self.current_url = None;
        self.page_title = None;
        self.loading = false;
        self.can_go_back = false;
        self.can_go_forward = false;
        self.address_dirty = false;
        self.address
            .update(cx, |address, cx| address.set_content(String::new(), cx));
        cx.notify();
    }

    pub fn navigate_to_input(&mut self, raw: String, cx: &mut Context<Self>) {
        let Some(target) = resolve_address(&raw) else {
            return;
        };
        let url = match target {
            AddressTarget::Url(url) => url,
            AddressTarget::Search(query) => search_url(&query),
        };
        self.forward_attempted = None;
        self.navigate_to_url(url, cx);
    }

    pub fn navigate_to_url(&mut self, url: String, cx: &mut Context<Self>) {
        let rejected = self.host.as_ref().is_some_and(|host| !host.load_url(&url));
        self.navigation_requested = true;
        self.loading = !rejected;
        self.navigation_error = rejected.then(invalid_address_error);
        self.current_url = Some(url);
        self.address_dirty = false;
        // Only the active tab's surface may be shown or take keyboard focus;
        // an agent navigating a background tab must not paint over, or steal
        // focus from, whatever tab is in front.
        self.apply_native_visibility(cx);
        self.echo_page_url(cx);
        if self.surface_visible {
            self.focus_page(cx);
        }
        cx.notify();
    }

    /// Create the native browser for a view that has a page to show but no host
    /// yet, and start loading it. Idempotent.
    ///
    /// `render` does this for the visible tab. The owner also calls it for a tab
    /// that is opened or navigated in the background (an agent `navigate` with
    /// another tab in front): that view is never rendered, so without this its
    /// page would not start loading until the user clicked the tab. The native
    /// view is created hidden and stays hidden until `sync_native_state` marks
    /// the tab visible.
    pub fn ensure_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.navigation_requested || self.host.is_some() || self.host_error.is_some() {
            return;
        }
        let Some(url) = self.current_url.clone() else {
            return;
        };
        self.build_webview(window, cx);
        if let Some(host) = self.host.clone()
            && !host.load_url(&url)
        {
            self.loading = false;
            self.navigation_error = Some(invalid_address_error());
            self.apply_native_visibility(cx);
            cx.notify();
        }
    }

    fn focus_page(&mut self, _cx: &mut Context<Self>) {
        if let Some(host) = self.host.clone() {
            host.focus();
        }
    }

    pub fn focus_default(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.navigation_requested {
            self.focus_page(cx);
            window.focus(&self.focus_handle, cx);
        } else {
            self.focus_address(window, cx);
        }
    }

    pub fn focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.address.update(cx, |address, cx| {
            address.select_all_text(cx);
        });
        window.focus(&self.address.read(cx).focus(), cx);
        self.reclaim_native_keyboard(cx);
        cx.notify();
    }

    /// The history matches shown under the omnibox while it holds edits.
    fn suggestions(&self, cx: &App) -> Vec<super::browser_state::HistorySuggestion> {
        if !self.address_focused || !self.address_dirty {
            return Vec::new();
        }
        let query = self.address.read(cx).content().to_string();
        super::browser_state::suggest(&query, SUGGESTION_LIMIT)
    }

    /// Up/Down walk the suggestions and wrap back to the typed text.
    fn move_suggestion(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = self.suggestions(cx).len();
        if count == 0 {
            return;
        }
        self.suggestion_index = match (self.suggestion_index, down) {
            (None, true) => Some(0),
            (None, false) => Some(count - 1),
            (Some(i), true) => (i + 1 < count).then_some(i + 1),
            (Some(i), false) => i.checked_sub(1),
        };
        cx.notify();
    }

    pub fn restore_address(&mut self, cx: &mut Context<Self>) {
        self.suggestion_index = None;
        self.address_dirty = false;
        self.echo_page_url(cx);
        cx.notify();
    }

    /// Whether the native view should be on screen right now. See
    /// [`should_show_native`].
    fn has_overlay_open(&self, _cx: &App) -> bool {
        self.active_inspection.is_some()
    }

    fn should_show(&self, cx: &App) -> bool {
        should_show_native(
            self.surface_visible,
            self.navigation_requested,
            self.navigation_error.is_some() || self.host_error.is_some(),
        ) && !self.has_overlay_open(cx)
    }

    /// Push the current show/hide decision to the native view, if it exists.
    ///
    /// Only hiding happens here: showing is owned by the page-area canvas,
    /// which syncs this frame's bounds first. Showing from an event would put
    /// a stale frame on screen — the host is created 800x600 at the window
    /// origin, so a tab re-shown before its first paint flashes there.
    fn apply_native_visibility(&self, cx: &App) {
        if let Some(host) = &self.host
            && !self.should_show(cx)
        {
            host.set_visible(false);
        }
    }

    /// Push from the owner (`sync_workspace_webviews`, and the active tab's
    /// render): whether this surface is the visible tab in its pane.
    /// Event-driven, not per frame, so the flag is stored and every later
    /// show/hide consults it.
    pub fn sync_native_state(&mut self, surface_visible: bool, cx: &mut Context<Self>) {
        let was_visible = self.surface_visible;
        self.surface_visible = surface_visible;

        let Some(host) = self.host.clone() else {
            return;
        };

        let show = self.should_show(cx);
        if !show {
            if host.native_focus_within() {
                self.reclaim_native_keyboard(cx);
            }
            host.set_visible(false);
        } else if !was_visible {
            // The canvas shows the native view after syncing bounds, so a tab
            // returning from another workspace never flashes at its previous
            // frame. Request the frame that paints it.
            cx.notify();
        }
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
        let native_lost_focus = !natively_focused && self.was_natively_focused;

        let window_focus = window.focused(cx);
        let window_focus_changed = window_focus != self.last_window_focus;

        if native_lost_focus && !window_focus_changed && self.focus_handle.is_focused(window) {
            self.reclaim_native_keyboard(cx);
        } else if native_became_focused && !window_focus_changed {
            if self.address.read(cx).focus().is_focused(window) {
                self.reclaim_native_keyboard(cx);
            } else {
                window.focus(&self.focus_handle, cx);
            }
        }

        self.was_natively_focused = natively_focused;
        self.last_window_focus = window_focus;
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = &self.host {
            host.go_back();
            self.can_go_back = host.can_go_back();
            self.can_go_forward = host.can_go_forward();
            cx.notify();
        }
    }

    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = &self.host {
            host.go_forward();
            self.can_go_back = host.can_go_back();
            self.can_go_forward = host.can_go_forward();
            cx.notify();
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = self.current_url.clone() {
            self.navigate_to_url(url, cx);
        } else if let Some(host) = &self.host
            && self.navigation_requested
        {
            host.reload();
            self.loading = true;
            cx.notify();
        }
    }

    pub fn hard_reload(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = &self.host
            && self.navigation_requested
        {
            host.hard_reload();
            self.loading = true;
            cx.notify();
        }
    }

    pub fn stop_loading(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = &self.host {
            host.stop();
            self.loading = false;
            cx.notify();
        }
    }

    pub fn toggle_devtools(&mut self) {
        if let Some(host) = &self.host {
            if host.is_devtools_open() {
                host.close_devtools();
            } else {
                host.open_devtools();
            }
        }
    }

    pub fn open_external(&self, cx: &mut Context<Self>) {
        if let Some(url) = &self.current_url {
            cx.open_url(url);
        }
    }

    pub fn webview_copy(&self) {
        if let Some(host) = &self.host {
            host.evaluate_script("document.execCommand('copy')");
        }
    }

    pub fn webview_cut(&self) {
        if let Some(host) = &self.host {
            host.evaluate_script("document.execCommand('cut')");
        }
    }

    pub fn webview_paste(&self) {
        if let Some(host) = &self.host {
            host.evaluate_script("document.execCommand('paste')");
        }
    }

    pub fn webview_select_all(&self) {
        if let Some(host) = &self.host {
            host.evaluate_script("document.execCommand('selectAll')");
        }
    }

    fn toolbar_button(
        &self,
        id: &'static str,
        icon: IconName,
        enabled: bool,
        tooltip: impl Into<SharedString>,
        theme: Theme,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let tooltip_str = tooltip.into();
        let base = div()
            .id(id)
            .size(px(26.0))
            .rounded(px(6.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor_default();
        if !enabled {
            return base.child(app_icon(icon, 14.0, theme.text_ghost));
        }
        base.hover(|element| element.bg(theme.overlay))
            .child(app_icon(icon, 14.0, theme.text_secondary))
            .tooltip(Tooltip::text(tooltip_str))
            .on_click(cx.listener(move |this, _, window, cx| {
                on_click(this, window, cx);
            }))
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let theme = Theme::current(cx);
        let has_page = self.navigation_requested;
        let secure = self.current_url.as_deref().is_some_and(is_secure_url);
        let progress = self.loading.then_some(0.65f32);
        let can_go_back = self.host.as_ref().is_some_and(|h| h.can_go_back());
        let can_go_forward = self.host.as_ref().is_some_and(|h| h.can_go_forward());

        div()
            .h(px(TOOLBAR_HEIGHT))
            .flex_none()
            .px(px(10.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .child(self.toolbar_button(
                "browser-back",
                IconName::ArrowLeft,
                can_go_back,
                "Back (⌘[)",
                theme,
                |this, _, cx| this.go_back(cx),
                cx,
            ))
            .child(self.toolbar_button(
                "browser-forward",
                IconName::ArrowRight,
                can_go_forward,
                "Forward (⌘])",
                theme,
                |this, _, cx| this.go_forward(cx),
                cx,
            ))
            .child(if self.loading {
                self.toolbar_button(
                    "browser-stop",
                    IconName::X,
                    true,
                    "Stop loading (Esc)",
                    theme,
                    |this, _, cx| this.stop_loading(cx),
                    cx,
                )
            } else {
                self.toolbar_button(
                    "browser-reload",
                    IconName::RotateCw,
                    has_page,
                    "Reload (⌘R)",
                    theme,
                    |this, _, cx| this.reload(cx),
                    cx,
                )
            })
            .child(
                div()
                    .id("browser-address-container")
                    .key_context(BROWSER_ADDRESS_KEY_CONTEXT)
                    .on_action(cx.listener(|this, _: &crate::common::input::Up, _, cx| {
                        this.move_suggestion(false, cx);
                    }))
                    .on_action(cx.listener(|this, _: &crate::common::input::Down, _, cx| {
                        this.move_suggestion(true, cx);
                    }))
                    .on_action(cx.listener(|this, _: &BrowserAddressCancel, window, cx| {
                        this.restore_address(cx);
                        this.focus_default(window, cx);
                    }))
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.inset)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .min_w_0()
                    .flex_1()
                    .mx(px(4.0))
                    .relative()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.focus_address(window, cx);
                        }),
                    )
                    .child(app_icon(
                        if secure {
                            IconName::Lock
                        } else {
                            IconName::Globe
                        },
                        12.0,
                        theme.text_tertiary,
                    ))
                    .child(div().flex_1().min_w_0().child(self.address.clone()))
                    .when_some(progress, |element, prog| {
                        element.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .h(px(2.0))
                                .w(gpui::relative(prog))
                                .rounded_full()
                                .bg(gpui::rgb(0x007AFF)),
                        )
                    })
                    .when_some(self.render_history_suggestions(cx), |element, panel| {
                        element.child(gpui::deferred(panel))
                    }),
            )
            .children(self.render_route_picker(theme, cx))
            .child(self.toolbar_button(
                "browser-inspect",
                IconName::Inspector,
                has_page,
                if self.inspecting {
                    "Exit Inspect Mode (Esc)"
                } else {
                    "Inspect Element (⌘⇧C)"
                },
                theme,
                |this, _, cx| this.toggle_inspect(cx),
                cx,
            ))
            .child(self.toolbar_button(
                "browser-open-external",
                IconName::ExternalLink,
                has_page,
                "Open in system browser",
                theme,
                |this, _, cx| this.open_external(cx),
                cx,
            ))
    }

    fn render_route_picker(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let route = cx.try_global::<BrowserRoute>()?.clone();
        if route.options.is_empty() {
            return None;
        }
        let selected = route.options.iter().find(|o| o.id == route.selected);
        let label = selected.map(|o| format!("Via {}", o.name));
        let handle = self.route_menu.clone();
        let trigger = div()
            .id("browser-route")
            .h(px(26.0))
            .px(px(6.0))
            .rounded(px(6.0))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.0))
            .text_size(px(12.0))
            .text_color(theme.text_secondary)
            .hover(|element| element.bg(theme.overlay))
            .child(app_icon(IconName::Globe, 14.0, theme.text_secondary))
            .children(label.map(|label| div().max_w(px(140.0)).truncate().child(label)));
        Some(dropdown_menu(
            trigger,
            "browser-route-menu",
            &handle,
            MenuAlign::BelowRight,
            move |_| {
                let pick = |id: String, name: String, enabled: bool| {
                    let choose = route.choose.clone();
                    let selected = route.selected == id;
                    MenuItem::new(name, move |_, cx| choose(id.clone(), cx))
                        .selected(selected)
                        .disabled(!enabled)
                };
                let mut items = vec![pick(String::new(), "Direct".to_string(), true)];
                for option in &route.options {
                    let name = if option.sharing {
                        format!("Through {}", option.name)
                    } else {
                        format!("Through {} (not sharing)", option.name)
                    };
                    items.push(pick(option.id.clone(), name, option.sharing));
                }
                items
            },
        ))
    }

    /// The dropdown under the omnibox while it holds edits: top history
    /// matches, click to navigate. Only proven while the field has focus
    /// and content — a committed URL in the field is not a query.
    fn render_history_suggestions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.address_focused || !self.address_dirty {
            return None;
        }
        let entries = self.suggestions(cx);
        if entries.is_empty() {
            return None;
        }
        let selected = self.suggestion_index;
        let theme = Theme::current(cx);
        let weak = cx.entity().downgrade();
        Some(
            div()
                .absolute()
                .top(px(32.0))
                .left_0()
                .right_0()
                .flex()
                .flex_col()
                .rounded(px(8.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface)
                .overflow_hidden()
                .children(entries.into_iter().enumerate().map(|(index, entry)| {
                    let weak = weak.clone();
                    let url = entry.url.clone();
                    div()
                        .id(ElementId::from(format!(
                            "browser-history-{}",
                            url.split("//").last().unwrap_or(&url)
                        )))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .hover(|s| s.bg(theme.overlay))
                        .when(selected == Some(index), |s| s.bg(theme.overlay))
                        // On press, not click: the press moves focus off the address
                        // field, which hides this list before a click could finish.
                        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                            cx.stop_propagation();
                            let _ = weak.update(cx, |this, cx| {
                                this.address.update(cx, |address, cx| {
                                    address.set_content(url.clone(), cx);
                                });
                                this.address_dirty = false;
                                this.navigate_to_url(url.clone(), cx);
                                this.focus_default(window, cx);
                            });
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_size(px(12.5))
                                .text_color(theme.text)
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(if entry.title.is_empty() {
                                    display_url(&entry.url).to_string()
                                } else {
                                    entry.title.clone()
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.text_tertiary)
                                .max_w(px(180.0))
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(display_url(&entry.url).to_string()),
                        )
                }))
                .into_any_element(),
        )
    }

    fn render_start_page(&self, theme: Theme) -> Div {
        div().flex_1().min_h_0().bg(theme.canvas)
    }

    fn render_host_error(&self, message: SharedString, theme: Theme) -> Div {
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(48.0))
            .pb(px(40.0))
            .bg(theme.canvas)
            .child(app_icon(IconName::TriangleAlert, 28.0, theme.text_tertiary))
            .child(
                div()
                    .mt(px(14.0))
                    .text_size(px(14.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text)
                    .child("Browser Unavailable"),
            )
            .child(
                div()
                    .mt(px(6.0))
                    .max_w(px(340.0))
                    .text_center()
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(theme.text_tertiary)
                    .child(message),
            )
    }

    fn render_navigation_error(
        &self,
        error: &NativeNavigationError,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let entity = cx.entity().downgrade();
        let host = self.current_url.as_deref().map(url_host).unwrap_or("");
        let title = error.title();
        let hint = error.hint(host);
        let error_detail = format!(
            "{} ({} error {})",
            error.localized_description, error.domain, error.code
        );

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(48.0))
            .pb(px(40.0))
            .bg(theme.canvas)
            .child(app_icon(IconName::Globe, 36.0, theme.text_tertiary))
            .child(
                div()
                    .mt(px(14.0))
                    .text_size(px(16.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text)
                    .child(title),
            )
            .child(
                div()
                    .mt(px(8.0))
                    .max_w(px(420.0))
                    .text_center()
                    .text_size(px(13.0))
                    .line_height(px(18.0))
                    .text_color(theme.text_secondary)
                    .child(hint),
            )
            .child(
                div()
                    .mt(px(6.0))
                    .max_w(px(420.0))
                    .text_center()
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .text_color(theme.text_ghost)
                    .child(error_detail),
            )
            .child(
                div().mt(px(18.0)).flex().items_center().gap(px(8.0)).child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(theme.surface)
                        .border_1()
                        .border_color(theme.border)
                        .text_size(px(12.0))
                        .text_color(theme.text)
                        .cursor_default()
                        .hover(|s| s.bg(theme.overlay))
                        .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                            if let Some(view) = entity.upgrade() {
                                view.update(cx, |this, cx| this.reload(cx));
                            }
                        })
                        .child("Try Reloading (⌘R)"),
                ),
            )
    }
    fn render_page_area(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let host = self.host.clone();
        let show_native = self.should_show(cx);
        let surface_size = self.surface_size.clone();
        let mut area = div().flex_1().min_h_0().relative().bg(theme.surface).child(
            canvas(
                move |bounds, window, _| {
                    surface_size.set(Some((
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    )));
                    if let Some(host) = &host {
                        host.sync_bounds(bounds, window.scale_factor());
                        host.set_visible(show_native);
                    }
                    window.insert_hitbox(bounds, HitboxBehavior::Normal)
                },
                move |_, _hitbox, _window, _| {},
            )
            .absolute()
            .size_full(),
        );
        if let Some(popover) = self.render_annotation_popover(theme, cx) {
            area = area.child(gpui::deferred(popover));
        }
        area
    }

    /// Floating annotation popover anchored to the picked element. The
    /// native webview sits above GPUI, so the owner's occlusion sync
    /// (via `overlay_open`) hides it and shows the frozen snapshot while
    /// this is open.
    fn render_annotation_popover(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let inspection = self.active_inspection.as_ref()?;
        let (sw, sh) = self.surface_size.get().unwrap_or((900.0, 700.0));
        let pop_w = 340.0;
        let pop_h = 220.0;
        let mut left = inspection.bounds.x as f32;
        let mut top = (inspection.bounds.y + inspection.bounds.height) as f32 + 8.0;
        if left + pop_w > sw {
            left = (sw - pop_w - 8.0).max(8.0);
        }
        if top + pop_h > sh {
            top = ((inspection.bounds.y as f32) - pop_h - 8.0).max(8.0);
        }
        left = left.max(8.0);
        top = top.max(8.0);

        let component_label = match (&inspection.component_name, &inspection.source_location) {
            (Some(c), Some(s)) => format!("<{c} />  •  {s}"),
            (Some(c), None) => format!("<{c} />"),
            (None, Some(s)) => s.clone(),
            (None, None) => console_shared::format::format_selector_label(&inspection.selector),
        };
        let thumb = self.annotation_screenshot.as_ref().and_then(|b64| {
            let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
            if bytes.is_empty() {
                return None;
            }
            Some(Arc::new(gpui::Image::from_bytes(
                gpui::ImageFormat::Png,
                bytes,
            )))
        });
        let include_screenshot = self.annotation_include_screenshot;
        let can_attach = !include_screenshot || self.annotation_screenshot.is_some();
        let entity = cx.entity().downgrade();
        let entity2 = entity.clone();
        let entity3 = entity.clone();
        let popover = div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(pop_w))
            .flex()
            .flex_col()
            .p_3()
            .rounded(px(10.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .shadow_lg()
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.text_secondary)
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(component_label),
            )
            .when_some(thumb, |element, image| {
                element.child(
                    div()
                        .mt_2()
                        .h(px(72.0))
                        .rounded(px(6.0))
                        .overflow_hidden()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.inset)
                        .child(
                            img(image)
                                .size_full()
                                .object_fit(gpui::ObjectFit::ScaleDown),
                        ),
                )
            })
            .child(div().mt_2().child(self.annotation_input.clone()))
            .child(
                div()
                    .id("browser-annotation-include-screenshot")
                    .mt_2()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_default()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        if let Some(view) = entity3.upgrade() {
                            view.update(cx, |this, cx| {
                                this.annotation_include_screenshot =
                                    !this.annotation_include_screenshot;
                                cx.notify();
                            });
                        }
                    })
                    .child(
                        div()
                            .size(px(14.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if include_screenshot {
                                theme.accent
                            } else {
                                theme.text_ghost
                            })
                            .bg(if include_screenshot {
                                theme.accent
                            } else {
                                gpui::transparent_black()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(include_screenshot, |box_| {
                                box_.child(app_icon(IconName::Check, 9.0, theme.on_inverse))
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.text_secondary)
                            .child("Send with screenshot"),
                    ),
            )
            .child(
                div()
                    .mt_2()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("browser-annotation-cancel")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(theme.border)
                            .text_size(px(12.0))
                            .text_color(theme.text_secondary)
                            .cursor_default()
                            .hover(|s| s.bg(theme.overlay))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                if let Some(view) = entity.upgrade() {
                                    view.update(cx, |this, cx| this.cancel_annotation(cx));
                                }
                            })
                            .child("Esc to Cancel"),
                    )
                    .child(
                        div()
                            .id("browser-annotation-attach")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(if can_attach {
                                theme.accent
                            } else {
                                theme.text_tertiary
                            })
                            .text_size(px(12.0))
                            .text_color(theme.on_inverse)
                            .cursor_default()
                            .hover(|s| if can_attach { s.opacity(0.9) } else { s })
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                if let Some(view) = entity2.upgrade() {
                                    view.update(cx, |this, cx| {
                                        let text =
                                            this.annotation_input.read(cx).content().to_string();
                                        this.commit_annotation(text, cx);
                                    });
                                }
                            })
                            .child(if can_attach {
                                "Attach to Chat"
                            } else if self.annotation_capture_failed {
                                "Capture failed — Esc"
                            } else {
                                "Capturing…"
                            }),
                    ),
            );
        Some(popover.into_any_element())
    }
}

impl Focusable for BrowserView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BrowserView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        self.reconcile_focus(window, cx);
        if self.loading {
            window.request_animation_frame();
        }
        if self.annotation_focus_pending {
            self.annotation_focus_pending = false;
            // The pick click leaves the webview as first responder; take
            // the keyboard back so the composer can type.
            self.reclaim_native_keyboard(cx);
            let input = self.annotation_input.clone();
            window.on_next_frame(move |window, cx| {
                window.focus(&input.read(cx).focus(), cx);
            });
        }
        if self.refocus_page_pending {
            self.refocus_page_pending = false;
            let page = self.focus_handle.clone();
            window.on_next_frame(move |window, _cx| {
                window.focus(&page, _cx);
            });
        }

        self.ensure_host(window, cx);

        let body = if let Some(error) = self.host_error.clone() {
            if let Some(host) = &self.host {
                host.set_visible(false);
            }
            self.render_host_error(error.into(), theme)
                .into_any_element()
        } else if let Some(ref error) = self.navigation_error {
            if let Some(host) = &self.host {
                host.set_visible(false);
            }
            self.render_navigation_error(error, theme, cx)
                .into_any_element()
        } else if self.navigation_requested {
            self.render_page_area(theme, cx).into_any_element()
        } else {
            if let Some(host) = &self.host {
                host.set_visible(false);
            }
            self.render_start_page(theme).into_any_element()
        };

        div()
            .id("browser-surface")
            .track_focus(&self.focus_handle)
            .key_context(BROWSER_KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &BrowserBack, _, cx| this.go_back(cx)))
            .on_action(cx.listener(|this, _: &BrowserForward, _, cx| this.go_forward(cx)))
            .on_action(cx.listener(|this, _: &BrowserReload, _, cx| this.reload(cx)))
            .on_action(cx.listener(|this, _: &BrowserHardReload, _, cx| this.hard_reload(cx)))
            .on_action(cx.listener(|this, _: &BrowserStop, _, cx| {
                // Two-step Esc (plan §8.3): first press closes the popover,
                // second press exits inspect mode.
                if this.active_inspection.is_some() {
                    this.cancel_annotation(cx);
                } else if this.inspecting {
                    this.toggle_inspect(cx);
                } else {
                    this.stop_loading(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &BrowserDevtools, _, _| this.toggle_devtools()))
            .on_action(cx.listener(|this, _: &BrowserToggleInspect, _, cx| {
                this.toggle_inspect(cx);
            }))
            .on_action(cx.listener(|this, _: &FocusBrowserAddress, window, cx| {
                this.focus_address(window, cx);
            }))
            .on_action(cx.listener(|this, _: &WebviewCopy, _, _| this.webview_copy()))
            .on_action(cx.listener(|this, _: &WebviewCut, _, _| this.webview_cut()))
            .on_action(cx.listener(|this, _: &WebviewPaste, _, _| this.webview_paste()))
            .on_action(cx.listener(|this, _: &WebviewSelectAll, _, _| this.webview_select_all()))
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .when(!self.chromeless, |el| el.child(self.render_toolbar(cx)))
            .child(body)
    }
}
