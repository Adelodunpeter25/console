//! Forwarded ports management and browser preview routing, per server.

use std::rc::Rc;

use gpui::Context;

use super::ConsoleDesktopApp;

/// Map a server's reported remote ports to local forwards through that
/// server's own client.
pub(crate) async fn map_ports(
    client: &console_core::ConsoleClient,
    ports: &[console_core::ForwardedPort],
) -> Vec<console_core::ForwardedPort> {
    let remotes: Vec<u16> = ports.iter().map(|port| port.port as u16).collect();
    let locals = client.local_forwards.ensure(&remotes).await;
    locals
        .into_iter()
        .map(|forward| {
            let project_id = ports
                .iter()
                .find(|p| p.port == forward.remote_port as i32)
                .and_then(|p| p.project_id.clone());
            console_core::ForwardedPort {
                port: forward.remote_port as i32,
                url: forward.local_url,
                project_id,
            }
        })
        .collect()
}

impl ConsoleDesktopApp {
    /// A browser tab hit a refused `localhost:port`. Ask the server to forward
    /// it (it probes first), refresh the local forwards, and reload the tab on
    /// the local port the forward landed on.
    pub(crate) fn forward_refused_local_port(
        &mut self,
        browser_id: &str,
        port: u16,
        cx: &mut Context<Self>,
    ) {
        let Some(server_id) = self.desk_server_id() else {
            return;
        };
        let Some(view) = self.browser_views.get(browser_id).cloned() else {
            return;
        };
        let client = self.client_for_server(&server_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            if client.ports.forward(port, None).await.is_err() {
                return;
            }
            let Ok(ports) = client.ports.list(None).await else {
                return;
            };
            let mapped = map_ports(&client, &ports).await;
            let local = mapped
                .iter()
                .find(|p| p.port == port as i32)
                .and_then(|p| console_ui::browser::local_url_port(&p.url));
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.forwarded_ports_by_server
                            .insert(server_id, Rc::from(mapped));
                        cx.notify();
                    });
                }
                let Some(local) = local else { return };
                view.update(cx, |view, cx| {
                    if let Some(url) = view.current_url() {
                        let url = url.replacen(&format!(":{port}"), &format!(":{local}"), 1);
                        view.navigate_to_url(url, cx);
                    }
                });
            });
        })
        .detach();
    }

    /// The forwarded ports of the server the workspace on screen belongs to.
    /// Port forwards belong to a server, not to an individual project.
    pub fn forwarded_ports_for_active_workspace(&self) -> Rc<[console_core::ForwardedPort]> {
        self.desk_server_id()
            .and_then(|id| self.forwarded_ports_by_server.get(&id).cloned())
            .unwrap_or_else(|| Rc::from([]))
    }

    /// Fetch the latest forwarded ports from the server on screen.
    pub fn fetch_forwarded_ports(&mut self, cx: &mut Context<Self>) {
        if let Some(server_id) = self.desk_server_id() {
            self.fetch_forwarded_ports_for_server(&server_id, cx);
        }
    }

    /// Fetch one server's forwarded ports, for the bus's `port` signal.
    pub(crate) fn fetch_forwarded_ports_for_server(
        &mut self,
        server_id: &str,
        cx: &mut Context<Self>,
    ) {
        let server_id = server_id.to_string();
        let client = self.client_for_server(&server_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            if let Ok(ports) = client.ports.list(None).await {
                let mapped = map_ports(&client, &ports).await;
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            let changed = this
                                .forwarded_ports_by_server
                                .get(&server_id)
                                .is_none_or(|current| current.as_ref() != mapped.as_slice());
                            if changed {
                                this.forwarded_ports_by_server
                                    .insert(server_id, Rc::from(mapped));
                                cx.notify();
                            }
                        });
                    }
                });
            }
        })
        .detach();
    }

    /// Unforward a port on the server on screen.
    pub fn unforward_port(&mut self, port: u16, cx: &mut Context<Self>) {
        let Some(server_id) = self.desk_server_id() else {
            return;
        };
        let client = self.client_for_server(&server_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            if let Ok(()) = client.ports.unforward(port, None).await {
                // Drop the local listener immediately; the next stream/list
                // reconciles anything left.
                client.local_forwards.remove(port).await;
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            if let Some(list) = this.forwarded_ports_by_server.get_mut(&server_id) {
                                let items = list
                                    .iter()
                                    .filter(|p| p.port != port as i32)
                                    .cloned()
                                    .collect::<Vec<_>>();
                                *list = Rc::from(items);
                            }
                            cx.notify();
                            // Reconcile with the server immediately after the optimistic
                            // removal so externally managed metadata stays authoritative.
                            this.fetch_forwarded_ports(cx);
                        });
                    }
                });
            }
        })
        .detach();
    }

    /// Open a forwarded port URL directly inside a workspace browser tab.
    pub fn open_port_in_browser(
        &mut self,
        url: String,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.open_browser_tab_with_url(Some(url), true, window, cx);
    }
}
