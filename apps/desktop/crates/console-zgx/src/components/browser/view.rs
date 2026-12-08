//! The browser tab surface and its toolbar (from `view.rs`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use zgx::{
    actions::{Action, KeyBinding, Keymap, Keystroke},
    compose::{Context, View, prelude::*},
    input::{Key, Modifiers},
    reactive::Signal,
    text_edit::InputMode,
    theme::token,
    web_view::{WebView, WebViewEvent, web_view},
};

use super::actions::{
    BROWSER_ADDRESS_KEY_CONTEXT, BROWSER_KEY_CONTEXT, BrowserAction, browser_keymap,
};
use super::address::*;
use super::browser_state::*;
use super::host::BrowserHost;
use crate::icons::{IconName, app_icon};

const TOOLBAR_HEIGHT: f32 = 42.0;
const SUGGESTION_LIMIT: usize = 10;

/// A script/driver result plus the live page identity at completion. The
/// committed tab URL lags behind `pushState` routes, so callers should prefer
/// `url`/`title` from here when they are present.
#[derive(Clone, Debug)]
pub struct ScriptOutcome {
    pub value: Result<String, String>,
    pub url: Option<String>,
    pub title: Option<String>,
}

/// Whether a browser tab's native view should be shown.
///
/// It is shown only when its tab is the visible one (`surface_visible`), it
/// has a page, and it is not in an error state.
pub fn should_show_native(surface_visible: bool, has_page: bool, has_error: bool) -> bool {
    surface_visible && has_page && !has_error
}

/// The browser tab surface. Plain state over zgx signals and a [`WebView`];
/// closures own clones of what they touch, since there is no entity to
/// `update` the way GPUI's `cx.listener` does.
pub struct BrowserView {
    web: WebView,
    address: Signal<String>,
    current_url: Signal<String>,
    page_title: Signal<String>,
    navigation_requested: Signal<bool>,
    loading: Signal<bool>,
    progress: Signal<f64>,
    can_go_back: Signal<bool>,
    can_go_forward: Signal<bool>,
    host_error: Signal<Option<String>>,
    address_dirty: Signal<bool>,
    suggestion_index: Signal<Option<usize>>,
    inspecting: Signal<bool>,
    surface_visible: Signal<bool>,
    script_results: Rc<RefCell<HashMap<String, ScriptOutcome>>>,
}

impl BrowserView {
    pub fn new(cx: &mut Context) -> Self {
        let web = BrowserHost::new(&cx.runtime()).web().clone();

        let this = Self {
            web: web.clone(),
            address: cx.state(String::new()),
            current_url: cx.state(String::new()),
            page_title: cx.state(String::new()),
            navigation_requested: cx.state(false),
            loading: cx.state(false),
            progress: cx.state(0.),
            can_go_back: cx.state(false),
            can_go_forward: cx.state(false),
            host_error: cx.state(None),
            address_dirty: cx.state(false),
            suggestion_index: cx.state(None),
            inspecting: cx.state(false),
            surface_visible: cx.state(false),
            script_results: Rc::new(RefCell::new(HashMap::new())),
        };

        let state = web.state();
        let (loading, progress, back, forward) = (
            this.loading.clone(),
            this.progress.clone(),
            this.can_go_back.clone(),
            this.can_go_forward.clone(),
        );
        cx.retain(cx.runtime().effect(move || {
            let state = state.get();
            loading.set(state.loading);
            progress.set(state.progress);
            back.set(state.can_go_back);
            forward.set(state.can_go_forward);
        }));

        // The webview's navigation and title events keep the tab state and
        // the persisted history in step (GPUI's on_nav_start / on_nav_finish
        // / on_title / on_ipc callbacks).
        let on_event = {
            let view = this.clone();
            web.on_event(move |event| view.handle_event(event))
        };
        cx.retain(on_event);

        // Whether the address field holds edits that differ from the page
        // (GPUI tracks this from the composer's Edited events).
        let address = this.address.clone();
        let current_url = this.current_url.clone();
        let dirty = this.address_dirty.clone();
        cx.retain(cx.runtime().effect(move || {
            let content = address.get();
            let url = current_url.get();
            dirty.set(!content.is_empty() && content != display_url(&url));
        }));

        this
    }

    fn handle_event(&self, event: &WebViewEvent) {
        match event {
            WebViewEvent::NavigationFailed { error, .. } => {
                // The webview reports failures through its state; surfaced in
                // `view()` via the same signal the GPUI host_error used.
                self.host_error.set(Some(error.clone()));
            }
            WebViewEvent::TitleChanged { title } => {
                let title = (!title.trim().is_empty()).then(|| title.clone());
                if let Some(actual) = &title
                    && !self.current_url.get().is_empty()
                {
                    record_title(&self.current_url.get(), actual);
                }
                self.page_title.set(title.unwrap_or_default());
                if let Some(url) = self.committed_url() {
                    self.commit_navigated_url(&url);
                }
            }
            WebViewEvent::UrlChanged { url } => {
                self.commit_navigated_url(url);
            }
            WebViewEvent::NavigationFinished { url } => {
                self.commit_navigated_url(url);
                self.inspecting.set(false);
            }
            WebViewEvent::NewWindowRequested { url } => {
                self.navigate_to_url(url.clone());
            }
            WebViewEvent::Message { body, .. } => self.handle_message(body),
            _ => {}
        }
    }

    /// Page messages: agent-run script results and in-page navigation
    /// notices (GPUI's `InspectorIpcMessage` handling).
    fn handle_message(&self, body: &str) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
            return;
        };
        match value.get("type").and_then(|t| t.as_str()) {
            Some("script_result") => {
                let request_id = value
                    .get("requestId")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_owned();
                let ok = value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                let outcome_value = if ok {
                    let raw = value
                        .get("value")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    Ok(cap_result(raw))
                } else {
                    Err(value
                        .get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Script failed")
                        .to_owned())
                };
                let url = value
                    .get("url")
                    .and_then(|v| v.as_str())
                    .filter(|u| !u.is_empty())
                    .map(str::to_owned);
                let title = value
                    .get("title")
                    .and_then(|v| v.as_str())
                    .filter(|t| !t.trim().is_empty())
                    .map(str::to_owned);
                let mut results = self.script_results.borrow_mut();
                if results.len() >= 64 {
                    results.clear();
                }
                results.insert(
                    request_id,
                    ScriptOutcome {
                        value: outcome_value,
                        url,
                        title,
                    },
                );
            }
            Some("url_changed") => {
                if let Some(url) = self.committed_url() {
                    self.commit_navigated_url(&url);
                }
            }
            _ => {}
        }
    }

    fn committed_url(&self) -> Option<String> {
        let url = self.web.url();
        (!url.is_empty()).then_some(url)
    }

    /// Record the webview's committed URL after a native navigation.
    /// Empty URLs are ignored so a transient blank never clobbers the bar.
    fn commit_navigated_url(&self, url: &str) {
        if url.is_empty() || self.current_url.get() == url {
            return;
        }
        record_visit(url, &self.page_title.get());
        self.current_url.set(url.to_owned());
    }

    pub fn tab_label(&self) -> Option<String> {
        let title = self.page_title.get();
        if !title.trim().is_empty() {
            return Some(title);
        }
        let url = self.current_url.get();
        (!url.is_empty()).then(|| default_browser_title(&url))
    }

    pub fn current_url(&self) -> Option<String> {
        let url = self.current_url.get();
        (!url.is_empty()).then_some(url)
    }

    pub fn page_title(&self) -> Option<String> {
        let title = self.page_title.get();
        (!title.is_empty()).then_some(title)
    }

    /// Google favicon service URL for the current page, if a URL is loaded.
    pub fn favicon_url(&self, size: u32) -> Option<String> {
        self.current_url().map(|url| favicon_url(&url, size))
    }

    pub fn is_loading(&self) -> bool {
        self.loading.get()
    }

    pub fn can_go_back(&self) -> bool {
        self.can_go_back.get()
    }

    pub fn can_go_forward(&self) -> bool {
        self.can_go_forward.get()
    }

    /// Run JavaScript in the live page.
    pub fn evaluate_script(&self, script: &str) {
        self.web.run_js(script);
    }

    /// Remove and return the result posted for `request_id`, if it arrived.
    pub fn take_script_result(&self, request_id: &str) -> Option<ScriptOutcome> {
        self.script_results.borrow_mut().remove(request_id)
    }

    /// Push from the owner: whether this surface is the visible tab in its
    /// pane. The zgx web view is laid out by the scene, so the flag only
    /// steers what `view()` mounts; the platform node hides itself when it
    /// is not in the tree.
    pub fn sync_native_state(&self, surface_visible: bool) {
        self.surface_visible.set(surface_visible);
    }

    /// Fully tear down the current page before this browser surface is
    /// removed from the inspector, so reopening starts a fresh session.
    pub fn close(&self) {
        self.web.close();
        self.navigation_requested.set(false);
        self.current_url.set(String::new());
        self.page_title.set(String::new());
        self.address.set(String::new());
        self.host_error.set(None);
        self.inspecting.set(false);
    }

    pub fn navigate_to_input(&self, raw: String) {
        let Some(target) = resolve_address(&raw) else {
            return;
        };
        let url = match target {
            AddressTarget::Url(url) => url,
            AddressTarget::Search(query) => search_url(&query),
        };
        self.navigate_to_url(url);
    }

    pub fn navigate_to_url(&self, url: String) {
        self.navigation_requested.set(true);
        self.host_error.set(None);
        self.current_url.set(url.clone());
        self.web.load_url(url.clone());
        self.suggestion_index.set(None);
        record_visit(&url, &self.page_title.get());
        if self.surface_visible.get() {
            self.web.focus();
        }
    }

    pub fn go_back(&self) {
        self.web.go_back();
    }

    pub fn go_forward(&self) {
        self.web.go_forward();
    }

    pub fn reload(&self) {
        if self.current_url().is_some() {
            self.web.reload();
        }
    }

    pub fn hard_reload(&self) {
        // zgx has no bypass-cache reload; a plain reload is the closest.
        self.reload();
    }

    pub fn stop_loading(&self) {
        self.web.stop();
    }

    pub fn toggle_devtools(&self) {
        self.web.open_devtools();
    }

    pub fn toggle_inspect(&self) {
        if !self.navigation_requested.get() {
            return;
        }
        let inspecting = !self.inspecting.get();
        self.inspecting.set(inspecting);
        self.evaluate_script(&format!(
            "if (typeof window.__consoleSetInspectMode === 'function') {{ window.__consoleSetInspectMode({inspecting}); }}"
        ));
    }

    pub fn open_external(&self) {
        if let Some(url) = self.current_url() {
            self.evaluate_script(&format!("window.open({});", js_string(&url)));
        }
    }

    pub fn focus_address(&self) {
        self.address
            .set(display_url(&self.current_url.get()).to_owned());
        self.address_dirty.set(false);
        self.suggestion_index.set(None);
    }

    /// Up/Down walk the suggestions and wrap back to the typed text.
    fn move_suggestion(&self, down: bool) {
        let count = self.suggestions().len();
        if count == 0 {
            return;
        }
        let index = self.suggestion_index.get();
        let next = match (index, down) {
            (None, true) => Some(0),
            (None, false) => Some(count - 1),
            (Some(i), true) => (i + 1 < count).then_some(i + 1),
            (Some(i), false) => i.checked_sub(1),
        };
        self.suggestion_index.set(next);
    }

    pub fn restore_address(&self) {
        self.suggestion_index.set(None);
        self.address
            .set(display_url(&self.current_url.get()).to_owned());
        self.address_dirty.set(false);
    }

    /// The history matches shown under the omnibox while it holds edits.
    fn suggestions(&self) -> Vec<HistorySuggestion> {
        let dirty = self.address_dirty.get();
        if !dirty {
            return Vec::new();
        }
        let query = self.address.get();
        suggest(&query, SUGGESTION_LIMIT)
    }

    fn has_error(&self) -> bool {
        self.host_error.get().is_some()
    }

    pub fn view(&self) -> View {
        let this = Rc::new(self.clone_handle());
        let toolbar = self.render_toolbar(this.clone());
        let suggestions = self.render_suggestions();
        let body = self.render_body();

        let mut root = column()
            .w_full()
            .h_full()
            .min_h(0.)
            .keymap(browser_keymap())
            .on_action({
                let this = this.clone();
                move |action: &BrowserAction, _| this.handle_action(*action)
            })
            .child(toolbar);
        if let Some(suggestions) = suggestions {
            root = root.child(suggestions);
        }
        root.child(body)
    }

    fn handle_action(&self, action: BrowserAction) {
        match action {
            BrowserAction::Back => self.go_back(),
            BrowserAction::Forward => self.go_forward(),
            BrowserAction::Reload => self.reload(),
            BrowserAction::HardReload => self.hard_reload(),
            BrowserAction::Stop => self.stop_loading(),
            BrowserAction::Devtools => self.toggle_devtools(),
            BrowserAction::ToggleInspect => self.toggle_inspect(),
            BrowserAction::FocusAddress => self.focus_address(),
            BrowserAction::AddressSubmit => {
                let picked = self
                    .suggestion_index
                    .get()
                    .and_then(|index| self.suggestions().into_iter().nth(index))
                    .map(|suggestion| suggestion.url);
                let raw = picked.unwrap_or_else(|| self.address.get());
                self.navigate_to_input(raw);
            }
            BrowserAction::AddressCancel => self.restore_address(),
            BrowserAction::AddressUp => self.move_suggestion(false),
            BrowserAction::AddressDown => self.move_suggestion(true),
        }
    }

    fn render_toolbar(&self, this: Rc<Self>) -> View {
        let has_page = self.navigation_requested.get();
        let secure = self.current_url().is_some_and(|url| is_secure_url(&url));
        let loading = self.loading.get();
        let back = self.can_go_back.get();
        let forward = self.can_go_forward.get();

        let mut toolbar = row()
            .h(TOOLBAR_HEIGHT)
            .w_full()
            .shrink_0()
            .px(10.)
            .gap(2.)
            .items_center()
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.surface"));

        toolbar = toolbar
            .child(icon_button(IconName::ArrowLeft, back, "Back (⌘[)", {
                let this = this.clone();
                move || this.handle_action(BrowserAction::Back)
            }))
            .child(icon_button(
                IconName::ArrowRight,
                forward,
                "Forward (⌘])",
                {
                    let this = this.clone();
                    move || this.handle_action(BrowserAction::Forward)
                },
            ))
            .child(if loading {
                icon_button(IconName::X, true, "Stop loading (Esc)", {
                    let this = this.clone();
                    move || this.handle_action(BrowserAction::Stop)
                })
            } else {
                icon_button(IconName::RotateCw, has_page, "Reload (⌘R)", {
                    let this = this.clone();
                    move || this.handle_action(BrowserAction::Reload)
                })
            });

        let address = self.address.clone();
        let this_container = this.clone();
        let address_field = text_input("Address", address)
            .h(28.)
            .grow()
            .min_w(0.)
            .px(8.)
            .rounded(6.)
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.overlay"))
            .text_size(12.)
            .text_color(token("console.text"))
            .input_mode(InputMode::Search)
            .placeholder("Search or enter website address (e.g. localhost:3000)")
            .keymap(
                Keymap::new()
                    .context(BROWSER_ADDRESS_KEY_CONTEXT)
                    .bind(
                        KeyBinding::new(
                            [Keystroke::new(Key::Enter, Modifiers::default())],
                            Action::new(BrowserAction::AddressSubmit),
                        )
                        .expect("valid address keybinding"),
                    )
                    .bind(
                        KeyBinding::new(
                            [Keystroke::new(Key::ArrowUp, Modifiers::default())],
                            Action::new(BrowserAction::AddressUp),
                        )
                        .expect("valid address keybinding"),
                    )
                    .bind(
                        KeyBinding::new(
                            [Keystroke::new(Key::ArrowDown, Modifiers::default())],
                            Action::new(BrowserAction::AddressDown),
                        )
                        .expect("valid address keybinding"),
                    ),
            )
            .on_action({
                let this = this_container.clone();
                move |action: &BrowserAction, _| this.handle_action(*action)
            });

        toolbar = toolbar
            .child(
                row()
                    .grow()
                    .min_w(0.)
                    .mx(4.)
                    .gap(6.)
                    .items_center()
                    .child(app_icon(
                        if secure {
                            IconName::Lock
                        } else {
                            IconName::Globe
                        },
                        12.,
                    ))
                    .child(address_field),
            )
            .child(icon_button(
                IconName::Inspector,
                has_page,
                "Inspect Element (⌘⇧C)",
                {
                    let this = this.clone();
                    move || this.handle_action(BrowserAction::ToggleInspect)
                },
            ))
            .child(icon_button(
                IconName::ExternalLink,
                has_page,
                "Open in system browser",
                {
                    let this = this;
                    move || this.open_external()
                },
            ));

        // Live progress under the toolbar while a page loads (the GPUI
        // original drew it inside the omnibox; a bar under the toolbar is
        // the same information without zgx absolute positioning).
        let loading = self.loading.clone();
        toolbar.child_when(
            move || loading.get().then_some(()),
            move |(), _| {
                row()
                    .h(2.)
                    .w_full()
                    .shrink_0()
                    .rounded(2.)
                    .bg(token("console.accent"))
            },
        )
    }

    /// The dropdown under the omnibox while it holds edits: top history
    /// matches, click to navigate.
    fn render_suggestions(&self) -> Option<View> {
        let entries = self.suggestions();
        if entries.is_empty() {
            return None;
        }
        let selected = self.suggestion_index.get();
        let this = Rc::new(self.clone_handle());
        let mut panel = column()
            .w_full()
            .shrink_0()
            .mx(10.)
            .rounded(8.)
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.surface"))
            .overflow_hidden();
        for (index, entry) in entries.into_iter().enumerate() {
            let label = if entry.title.is_empty() {
                display_url(&entry.url).to_owned()
            } else {
                entry.title.clone()
            };
            let url = entry.url.clone();
            let click = this.clone();
            panel = panel.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .px(10.)
                    .py(6.)
                    .selected_when(move || selected == Some(index))
                    .hover(|style| style.bg(token("console.overlay")))
                    .on_click(move || {
                        click.address.set(display_url(&url).to_owned());
                        click.navigate_to_url(url.clone());
                    })
                    .child(
                        text(label)
                            .grow()
                            .min_w(0.)
                            .truncate()
                            .text_size(12.)
                            .text_color(token("console.text")),
                    )
                    .child(
                        text(display_url(&entry.url).to_owned())
                            .shrink_0()
                            .max_w(180.)
                            .truncate()
                            .text_size(11.)
                            .text_color(token("console.text_tertiary")),
                    ),
            );
        }
        Some(panel)
    }

    fn render_body(&self) -> View {
        if let Some(error) = self.host_error.get() {
            return empty_state(IconName::TriangleAlert, "Browser Unavailable", error);
        }
        if self.navigation_requested.get() {
            return web_view(&self.web)
                .w_full()
                .grow()
                .min_h(0.)
                .bg(token("console.canvas"));
        }
        empty_state(
            IconName::Globe,
            "No page loaded",
            "Search or enter a website address above, or open a localhost dev server.",
        )
    }

    /// A cheap shared handle: the struct is all `Rc`/signal fields, so a
    /// manual clone is a clone.
    fn clone_handle(&self) -> Self {
        Self {
            web: self.web.clone(),
            address: self.address.clone(),
            current_url: self.current_url.clone(),
            page_title: self.page_title.clone(),
            navigation_requested: self.navigation_requested.clone(),
            loading: self.loading.clone(),
            progress: self.progress.clone(),
            can_go_back: self.can_go_back.clone(),
            can_go_forward: self.can_go_forward.clone(),
            host_error: self.host_error.clone(),
            address_dirty: self.address_dirty.clone(),
            suggestion_index: self.suggestion_index.clone(),
            inspecting: self.inspecting.clone(),
            surface_visible: self.surface_visible.clone(),
            script_results: self.script_results.clone(),
        }
    }
}

impl Clone for BrowserView {
    fn clone(&self) -> Self {
        self.clone_handle()
    }
}

/// Cap an agent-run script result the way `agent_script.rs` did: a huge
/// payload is truncated before it travels into history.
fn cap_result(value: &str) -> String {
    const MAX: usize = 32 * 1024;
    if value.len() <= MAX {
        return value.to_owned();
    }
    let mut end = MAX;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…[truncated]", &value[..end])
}

/// A centred empty state (GPUI's `empty_state` helper, local here because
/// `components/common.rs` does not carry one).
pub fn empty_state(icon: IconName, title: &str, body: impl Into<String>) -> View {
    column()
        .w_full()
        .grow()
        .items_center()
        .justify_center()
        .gap(8.)
        .p(16.)
        .child(app_icon(icon, 24.))
        .child(
            text(title)
                .text_size(13.)
                .font_weight(600)
                .text_color(token("console.text_secondary")),
        )
        .child(
            text(body.into())
                .text_size(12.)
                .line_height(18.)
                .text_wrap(true)
                .text_color(token("console.text_tertiary")),
        )
}

/// A JavaScript string literal, including the quotes.
fn js_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len() + 2);
    escaped.push('"');
    for character in value.chars() {
        match character {
            '"' | '\\' => {
                escaped.push('\\');
                escaped.push(character);
            }
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            _ => escaped.push(character),
        }
    }
    escaped.push('"');
    escaped
}

/// A small square toolbar button: ghost when disabled, hoverable and
/// clickable when enabled (GPUI's `toolbar_button` helper).
fn icon_button(icon: IconName, enabled: bool, tip: &str, on_click: impl FnMut() + 'static) -> View {
    let mut button = row()
        .w(26.)
        .h(26.)
        .shrink_0()
        .rounded(6.)
        .items_center()
        .justify_center()
        .tooltip(tip)
        .text_color(if enabled {
            token("console.text_secondary")
        } else {
            token("console.text_ghost")
        });
    if enabled {
        button = button
            .hover(|style| style.bg(token("console.overlay")))
            .on_click(on_click);
    }
    button.child(app_icon(icon, 14.))
}
