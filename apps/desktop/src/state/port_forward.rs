//! Forwarded ports management and browser preview routing, per server.

use std::rc::Rc;

use gpui::Context;

use super::ConsoleDesktopApp;

/// Map a server's reported remote ports to local forwards through that
/// server's own client.
async fn map_ports(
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
    /// One reconnecting SSE stream for a server's forwarded ports. The caller
    /// keeps the task; dropping it stops the stream.
    pub(crate) fn spawn_port_stream(
        &self,
        server_id: String,
        url: String,
        cx: &mut Context<Self>,
    ) -> gpui::Task<()> {
        let transport = self.transport;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            use futures_util::StreamExt;
            loop {
                let client = super::environments::client_for_env(&server_id, &url).await;
                match transport.watch_ports(&client, None).await {
                    Ok(mut stream) => {
                        while let Some(Ok(ports)) = stream.next().await {
                            let mapped = map_ports(&client, &ports).await;
                            let _ = cx.update(|cx| {
                                if let Some(app) = entity.upgrade() {
                                    app.update(cx, |this, cx| {
                                        let changed = this
                                            .forwarded_ports_by_server
                                            .get(&server_id)
                                            .is_none_or(|current| {
                                                current.as_ref() != mapped.as_slice()
                                            });
                                        if changed {
                                            this.forwarded_ports_by_server
                                                .insert(server_id.clone(), Rc::from(mapped));
                                            cx.notify();
                                        }
                                    });
                                }
                            });
                        }
                    }
                    Err(error) => log::debug!("Port stream for {server_id} reconnecting: {error}"),
                }
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        })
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
        let Some(server_id) = self.desk_server_id() else {
            return;
        };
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
