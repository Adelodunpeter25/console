//! The native page host for a browser tab (from `host.rs`).
//!
//! The GPUI original wrapped a macOS `SystemWebviewHost` with callbacks and
//! geometry syncing. zgx lays its own page view out and reports navigation
//! through [`WebViewEvent`](zgx::web_view::WebViewEvent), so what remains here
//! is the configured controller: the same user agent and profile the GPUI host
//! used.

use zgx::{
    reactive::Runtime,
    web_view::{WebView, WebViewOptions},
};

pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) \
     AppleWebKit/537.36 (KHTML, like Gecko) Chrome/153.0.0.0 Safari/537.36";

/// The page surface behind a browser tab.
pub struct BrowserHost {
    web: WebView,
}

impl BrowserHost {
    pub fn new(runtime: &Runtime) -> Self {
        Self {
            web: WebView::new(
                runtime,
                WebViewOptions {
                    user_agent: Some(USER_AGENT.to_owned()),
                    ..WebViewOptions::default()
                },
            ),
        }
    }

    pub fn web(&self) -> &WebView {
        &self.web
    }
}
