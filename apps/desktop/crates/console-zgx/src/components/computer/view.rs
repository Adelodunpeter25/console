//! Computer viewer: chrome around the page decoding the server's H.264 desktop
//! stream (`/api/computer/player`), ported from GPUI `console-ui/src/computer/`.
//!
//! The GPUI/native focus reconciliation is dropped: zgx owns focus.

use std::cell::RefCell;
use std::rc::Rc;

use console_core::ConsoleClient;
use zgx::{
    compose::{Context, Tasks, View, prelude::*},
    reactive::Signal,
    theme::token,
    web_view::{WebView, WebViewEvent, WebViewOptions, web_view},
};

use crate::components::browser::empty_state;
use crate::icons::IconName;

/// The Computer inspector surface: the full-area stream plus the clipboard
/// bridge the player page drives over `window.__consoleComputer`.
pub struct ComputerViewer {
    client: ConsoleClient,
    web: WebView,
    tasks: Tasks,
    base_url: Rc<RefCell<Option<String>>>,
    auth_token: Rc<RefCell<Option<String>>>,
    loaded_player_url: Rc<RefCell<Option<String>>>,
    stream_status: Signal<Option<String>>,
    last_shared_clipboard: Rc<RefCell<Option<String>>>,
}

impl ComputerViewer {
    pub fn new(client: ConsoleClient, cx: &mut Context) -> Self {
        let web = WebView::new(&cx.runtime(), WebViewOptions::default());
        let this = Self {
            client,
            web: web.clone(),
            tasks: cx.tasks(),
            base_url: Rc::new(RefCell::new(None)),
            auth_token: Rc::new(RefCell::new(None)),
            loaded_player_url: Rc::new(RefCell::new(None)),
            stream_status: cx.state(None),
            last_shared_clipboard: Rc::new(RefCell::new(None)),
        };

        let on_event = {
            let view = this.clone();
            web.on_event(move |event| view.player_event(event))
        };
        cx.retain(on_event);

        this.connect();
        this
    }

    pub fn connect(&self) {
        let client = self.client.clone();
        let this = Rc::new(self.clone_handle());
        self.tasks.spawn(async move {
            let base_url = client.base_url().await;
            let auth_token = client.transport().auth_token().await;
            let trimmed = base_url.trim_end_matches('/').to_string();
            *this.base_url.borrow_mut() = (!trimmed.is_empty()).then_some(trimmed);
            *this.auth_token.borrow_mut() = auth_token;
            this.start_stream();
        });
    }

    fn start_stream(&self) {
        let Some(base) = self.base_url.borrow().clone() else {
            self.stream_status.set(Some("not connected".to_string()));
            return;
        };
        let token_qs = self
            .auth_token
            .borrow()
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| format!("?token={}", urlencoding_component(t)))
            .unwrap_or_default();
        let player_url = format!("{base}/api/computer/player{token_qs}");
        if self.loaded_player_url.borrow().as_deref() != Some(player_url.as_str()) {
            *self.loaded_player_url.borrow_mut() = Some(player_url.clone());
            self.web.load_url(player_url);
        }
        self.stream_status.set(Some("connecting".to_string()));
    }

    fn player_event(&self, event: &WebViewEvent) {
        let WebViewEvent::Message { body, .. } = event else {
            return;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
            return;
        };
        match value.get("type").and_then(|t| t.as_str()) {
            Some("status") => {
                self.stream_status.set(
                    value
                        .get("status")
                        .and_then(|s| s.as_str())
                        .map(|s| s.to_string()),
                );
            }
            Some("clipboard") => {
                let Some(text) = value.get("text").and_then(|s| s.as_str()) else {
                    return;
                };
                if self.last_shared_clipboard.borrow().as_deref() == Some(text) {
                    return;
                }
                *self.last_shared_clipboard.borrow_mut() = Some(text.to_string());
                // Echo the shared clipboard back into the page so both sides
                // agree; zgx has no clipboard service to write into here.
                let escaped = text
                    .replace('\\', "\\\\")
                    .replace('\'', "\\'")
                    .replace('\n', "\\n")
                    .replace('\r', "\\r");
                self.web.run_js(&format!(
                    "window.__consoleComputer && window.__consoleComputer.setClipboard('{escaped}')"
                ));
            }
            _ => {}
        }
    }

    pub fn close(&self) {
        self.web
            .run_js("window.__consoleComputer && window.__consoleComputer.stop()");
        self.web.close();
        self.stream_status.set(None);
        *self.last_shared_clipboard.borrow_mut() = None;
    }

    pub fn stream_status(&self) -> Option<String> {
        self.stream_status.get()
    }

    pub fn view(&self) -> View {
        let error = self.base_url.borrow().is_none();
        let mut area = column()
            .w_full()
            .h_full()
            .min_h(0.)
            .bg(token("console.surface"))
            .grow();
        if error {
            area = area.child(empty_state(
                IconName::Terminal,
                "Computer viewer unavailable",
                "Connect to a server to stream its desktop.",
            ));
        } else {
            area = area.child(web_view(&self.web).w_full().grow().min_h(0.));
        }
        column()
            .w_full()
            .h_full()
            .min_h(0.)
            .bg(token("console.surface"))
            .child(area)
    }

    fn clone_handle(&self) -> Self {
        Self {
            client: self.client.clone(),
            web: self.web.clone(),
            tasks: self.tasks.clone(),
            base_url: self.base_url.clone(),
            auth_token: self.auth_token.clone(),
            loaded_player_url: self.loaded_player_url.clone(),
            stream_status: self.stream_status.clone(),
            last_shared_clipboard: self.last_shared_clipboard.clone(),
        }
    }
}

impl Clone for ComputerViewer {
    fn clone(&self) -> Self {
        self.clone_handle()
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
