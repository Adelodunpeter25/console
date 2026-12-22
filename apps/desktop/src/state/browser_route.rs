//! The browser panel's route through another server. The server on this
//! computer carries the traffic; this keeps WebKit pointed at its proxy.

use super::ConsoleDesktopApp;
use console_core::services::{egress_status, panel_proxy, update_egress};
use console_ui::browser::{BrowserRoute, RouteOption, set_web_proxy};
use gpui::{App, Context, WeakEntity};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const RETRY: Duration = Duration::from_secs(15);
const REFRESH: Duration = Duration::from_secs(300);

fn saved_path() -> PathBuf {
    console_core::utils::storage_directory().join("browser-proxy-port")
}

impl ConsoleDesktopApp {
    /// Apply the last proxy before any page loads, so a restart never sends
    /// pages directly while the local server is still being reached.
    pub(crate) fn start_browser_route(&mut self, cx: &mut Context<Self>) {
        if let Some(port) = std::fs::read_to_string(saved_path())
            .ok()
            .and_then(|saved| saved.trim().parse().ok())
            && let Err(error) = set_web_proxy(Some(port))
        {
            log::warn!("browser route: {error}");
        }
        cx.spawn(async move |app, cx| {
            loop {
                let Ok(task) = app.update(cx, |this, cx| this.load_browser_route(None, cx)) else {
                    return;
                };
                let wait = if task.await { REFRESH } else { RETRY };
                cx.background_executor().timer(wait).await;
            }
        })
        .detach();
    }

    pub(crate) fn refresh_browser_route(&mut self, cx: &mut Context<Self>) {
        self.load_browser_route(None, cx).detach();
    }

    /// Read the route from the local server, after changing it when `choose`
    /// is given, and apply it. Resolves to false to try again soon.
    fn load_browser_route(
        &mut self,
        choose: Option<String>,
        cx: &mut Context<Self>,
    ) -> gpui::Task<bool> {
        let client = console_core::connections::shared().get("default-local");
        cx.spawn(async move |app, cx| {
            let Some(client) = client else {
                return false;
            };
            let transport = client.transport();
            let loaded = async {
                let status = match choose {
                    Some(id) => {
                        update_egress(transport, serde_json::json!({ "panel": id })).await?
                    }
                    None => egress_status(transport).await?,
                };
                let port = if status.panel.is_empty() {
                    None
                } else {
                    let url = panel_proxy(transport).await?;
                    let port = url.rsplit(':').next().and_then(|p| p.parse::<u16>().ok());
                    Some(port.ok_or_else(|| anyhow::anyhow!("bad proxy address {url}"))?)
                };
                anyhow::Ok((status, port))
            }
            .await;
            let (status, port) = match loaded {
                Ok(loaded) => loaded,
                Err(error) => {
                    log::warn!("browser route: {error:#}");
                    return false;
                }
            };
            let weak = app.clone();
            cx.update(|cx| apply(weak, status, port, cx));
            true
        })
    }
}

fn apply(
    app: WeakEntity<ConsoleDesktopApp>,
    status: console_core::services::EgressStatus,
    port: Option<u16>,
    cx: &mut App,
) {
    if let Err(error) = set_web_proxy(port) {
        log::warn!("browser route: {error}");
        // Unsupported system: offer no picker.
        return;
    }
    let saved = match port {
        Some(port) => std::fs::write(saved_path(), port.to_string()),
        None => std::fs::remove_file(saved_path()),
    };
    if let Err(error) = saved
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("browser route: {error}");
    }
    cx.set_global(BrowserRoute {
        selected: status.panel,
        options: status
            .peers
            .into_iter()
            .map(|p| RouteOption {
                id: p.id,
                name: p.name,
                sharing: p.share,
            })
            .collect(),
        choose: Rc::new(move |id, cx| {
            if let Some(app) = app.upgrade() {
                app.update(cx, |this, cx| {
                    this.load_browser_route(Some(id), cx).detach();
                });
            }
        }),
    });
    cx.refresh_windows();
}
