//! Server-wide event stream: one connection per server, so a change made on
//! another device lands here without polling and without a refetch on switch.
//!
//! Every frame carries a per-server sequence (resume cursor) and a per-entity
//! version (apply only if newer). Session events are adopted by fetching the
//! one header that changed; project events refetch that server's lists; a
//! `reset` means the cursor fell out of the server's ring (or the server
//! restarted) and the lists are refetched once.

use std::collections::HashSet;
use std::time::Duration;

use console_core::types::session::session_list_item_from_header;
use console_core::{
    AutomationEvent, BusEvent, BusFrame, NotificationEvent, ServerStatus, SessionHeader,
    SessionHeaderExt, SessionListItem, WebhookEvent,
};
use futures_util::StreamExt;
use gpui::{Context, Task};
use std::rc::Rc;

use super::ConsoleDesktopApp;

const BUS_RECONNECT_DELAY: Duration = Duration::from_secs(3);

impl ConsoleDesktopApp {
    /// Keep one bus stream open per saved server. A stream starts once that
    /// server's first list fetch has produced a cursor, is replaced when the
    /// address changes, and is dropped when the server is removed.
    pub(crate) fn sync_bus_streams(&mut self, cx: &mut Context<Self>) {
        let wanted: std::collections::HashMap<String, String> = self
            .environments
            .iter()
            .map(|e| (e.id.clone(), e.url.clone()))
            .collect();
        self.bus_streams
            .retain(|id, (url, _)| wanted.get(id) == Some(url));

        let active: HashSet<String> = wanted.keys().cloned().collect();
        self.bus_cursors.retain(|id, _| active.contains(id));
        self.bus_versions
            .retain(|(server, _, _), _| active.contains(server));

        for (env_id, url) in wanted {
            if self.bus_streams.contains_key(&env_id) || !self.bus_cursors.contains_key(&env_id) {
                continue;
            }
            let task = self.spawn_bus_stream(env_id.clone(), url.clone(), cx);
            self.bus_streams.insert(env_id, (url, task));
        }
    }

    fn spawn_bus_stream(&self, env_id: String, url: String, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |entity, cx| {
            let device_id = crate::persistence::load_server_auth(&url)
                .map(|auth| auth.device_id)
                .filter(|id| !id.is_empty());
            loop {
                let since = cx.update(|cx| {
                    entity
                        .upgrade()
                        .and_then(|app| app.read(cx).bus_cursors.get(&env_id).copied())
                });
                let client = super::environments::client_for_env(&env_id, &url).await;
                let connections = console_core::connections::shared();

                match client.events.stream(since).await {
                    Ok(mut stream) => {
                        connections.set_status(&env_id, ServerStatus::Online);
                        let _ = cx.update(|cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, cx| {
                                    // The old per-feature streams sent an
                                    // initial snapshot on connect; keep that
                                    // contract for ports, automations, webhooks,
                                    // and suggestions the bus does not replay.
                                    this.refresh_server_extras(&env_id, cx);
                                    this.reload_open_suggestions(cx);
                                });
                            }
                        });
                        while let Some(frame) = stream.next().await {
                            match frame {
                                Ok(BusFrame::Event(event)) => {
                                    // Our own write already showed locally; skip
                                    // its echo but keep the cursor moving so a
                                    // reconnect does not replay it.
                                    if device_id.as_deref().is_some()
                                        && event.origin.as_deref() == device_id.as_deref()
                                    {
                                        let _ = cx.update(|cx| {
                                            if let Some(app) = entity.upgrade() {
                                                app.update(cx, |this, _cx| {
                                                    this.advance_bus_cursor(&env_id, event.seq)
                                                });
                                            }
                                        });
                                        continue;
                                    }
                                    let _ = cx.update(|cx| {
                                        if let Some(app) = entity.upgrade() {
                                            app.update(cx, |this, cx| {
                                                this.handle_bus_event(&env_id, event, cx)
                                            });
                                        }
                                    });
                                }
                                Ok(BusFrame::Reset(reset)) => {
                                    let _ = cx.update(|cx| {
                                        if let Some(app) = entity.upgrade() {
                                            app.update(cx, |this, cx| {
                                                this.handle_bus_reset(&env_id, reset.seq, cx)
                                            });
                                        }
                                    });
                                }
                                Err(err) => {
                                    log::debug!("Event stream for {env_id} ended: {err}");
                                    break;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        log::debug!("Event stream for {env_id} reconnecting: {err:#}");
                        connections.note_failure(&env_id, &err);
                    }
                }

                // A dropped stream is this server's offline signal until it
                // connects again. An unpaired server keeps its 401 state.
                if connections.status(&env_id) != ServerStatus::Unauthorized {
                    connections.set_status(&env_id, ServerStatus::Offline);
                }
                cx.background_executor().timer(BUS_RECONNECT_DELAY).await;
            }
        })
    }

    pub(crate) fn advance_bus_cursor(&mut self, env_id: &str, seq: i64) {
        if seq <= 0 {
            return;
        }
        let current = self.bus_cursors.entry(env_id.to_string()).or_insert(seq);
        if seq > *current {
            *current = seq;
        }
    }

    fn accept_bus_version(&mut self, env_id: &str, entity: &str, id: &str, version: i64) -> bool {
        let key = (env_id.to_string(), entity.to_string(), id.to_string());
        if self
            .bus_versions
            .get(&key)
            .is_some_and(|held| version <= *held)
        {
            return false;
        }
        self.bus_versions.insert(key, version);
        true
    }

    fn handle_bus_event(&mut self, env_id: &str, event: BusEvent, cx: &mut Context<Self>) {
        self.advance_bus_cursor(env_id, event.seq);
        let id = event.id.clone();
        match event.entity.as_str() {
            "session" => {
                if !self.accept_bus_version(env_id, "session", &id, event.version) {
                    return;
                }
                if event.op == "deleted" {
                    self.remove_session_from_server(env_id, &id, cx);
                } else {
                    self.refresh_session_header(env_id, &id, cx);
                }
            }
            "message" => {
                // The id is the message's; the chat to refresh rides in the
                // payload. Header fetches are guarded by updated_at, so a
                // burst of messages collapses into the newest state.
                if let Some(session_id) = message_session_id(&event) {
                    self.refresh_session_header(env_id, &session_id, cx);
                }
            }
            "project" => {
                if self.accept_bus_version(env_id, "project", &id, event.version) {
                    self.load_environment_sessions(env_id.to_string(), cx);
                }
            }
            "notification" => {
                if let Some(data) = event.data.as_deref() {
                    match serde_json::from_str::<NotificationEvent>(data) {
                        Ok(notification) => {
                            self.handle_notification_event(env_id, notification, cx)
                        }
                        Err(err) => log::debug!("Bad notification payload: {err}"),
                    }
                }
            }
            "port" => self.fetch_forwarded_ports_for_server(env_id, cx),
            "automation" => {
                if !self.accept_bus_version(env_id, "automation", &id, event.version) {
                    return;
                }
                if let Some(data) = event.data.as_deref() {
                    match serde_json::from_str::<AutomationEvent>(data) {
                        Ok(ev) => self.apply_automation_event(env_id, ev),
                        Err(err) => log::debug!("Bad automation payload: {err}"),
                    }
                }
            }
            "webhook" => {
                if !self.accept_bus_version(env_id, "webhook", &id, event.version) {
                    return;
                }
                if let Some(data) = event.data.as_deref() {
                    match serde_json::from_str::<WebhookEvent>(data) {
                        Ok(ev) => self.apply_webhook_event(env_id, ev),
                        Err(err) => log::debug!("Bad webhook payload: {err}"),
                    }
                }
            }
            // Layout, settings and run frames do not change a list row here:
            // the open views read them on demand, and a stale layout write is
            // answered with 409 so it is handled at the call site.
            _ => {}
        }
        cx.notify();
    }

    fn handle_bus_reset(&mut self, env_id: &str, seq: i64, cx: &mut Context<Self>) {
        // The old cursor is meaningless after a restart or ring overflow.
        // Versions are dropped too so the refetched state wins.
        self.bus_cursors.insert(env_id.to_string(), seq);
        self.bus_versions
            .retain(|(server, _, _), _| server != env_id);
        self.load_environment_sessions(env_id.to_string(), cx);
        self.refresh_server_extras(env_id, cx);
    }

    /// Refetch the per-server state the bus does not carry as entities: the
    /// automation and webhook lists, and the forwarded ports (a bare `port`
    /// signal says only that the list changed).
    fn refresh_server_extras(&mut self, env_id: &str, cx: &mut Context<Self>) {
        let Some(url) = self.env_url(env_id) else {
            return;
        };
        let server_id = env_id.to_string();
        let request_url = url.clone();
        cx.spawn(async move |entity, cx| {
            let client = super::environments::client_for_env(&server_id, &request_url).await;
            let (automations, webhooks, ports) = futures::join!(
                client.automations.list(None),
                client.webhooks.list(None),
                client.ports.list(None)
            );
            let mapped = match ports {
                Ok(ports) => Some(super::port_forward::map_ports(&client, &ports).await),
                Err(_) => None,
            };
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if this.env_url(&server_id).as_deref() != Some(url.as_str()) {
                            return;
                        }
                        if let Ok(list) = automations {
                            this.automations_by_server.insert(server_id.clone(), list);
                        }
                        if let Ok(list) = webhooks {
                            this.webhooks_by_server.insert(server_id.clone(), list);
                        }
                        if let Some(mapped) = mapped {
                            this.forwarded_ports_by_server
                                .insert(server_id.clone(), Rc::from(mapped));
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn refresh_session_header(&mut self, env_id: &str, session_id: &str, cx: &mut Context<Self>) {
        let Some(url) = self.env_url(env_id) else {
            return;
        };
        let env_id = env_id.to_string();
        let session_id = session_id.to_string();
        let request_url = url.clone();
        cx.spawn(async move |entity, cx| {
            let client = super::environments::client_for_env(&env_id, &request_url).await;
            match client.sessions.header(&session_id).await {
                Ok(header) => {
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                // Removed or re-pointed while the fetch was in
                                // flight.
                                if this.env_url(&env_id).as_deref() != Some(url.as_str()) {
                                    return;
                                }
                                this.upsert_session_header(&env_id, header, cx);
                            });
                        }
                    });
                }
                Err(err) => log::debug!("Failed to refresh session {session_id}: {err:#}"),
            }
        })
        .detach();
    }

    fn upsert_session_header(
        &mut self,
        env_id: &str,
        header: SessionHeader,
        cx: &mut Context<Self>,
    ) {
        let item = session_list_item_from_header(&header);
        let id = item.id.clone();
        self.session_env_hint.insert(id.clone(), env_id.to_string());
        self.edit_server_sessions(env_id, |list| {
            if let Some(current) = list.iter().find(|s| s.id == id)
                && current.updated_at > item.updated_at
            {
                // A slower fetch answered after a newer one.
                return;
            }
            list.retain(|s| s.id != id);
            list.push(item);
            list.sort_by(|a, b| session_rank(b).cmp(&session_rank(a)));
        });

        let list = self.sessions_by_env.get(env_id).cloned();
        if let Some(list) = list
            && self.sync_session_titles_in_panes(&list)
        {
            self.persist_workspaces();
        }
        self.refresh_dock_badge();
        cx.notify();
    }

    fn remove_session_from_server(
        &mut self,
        env_id: &str,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.edit_server_sessions(env_id, |list| list.retain(|s| s.id != session_id));
        self.forget_session_caches(env_id, session_id);
        self.sweep_dead_workspaces(cx);
        self.refresh_dock_badge();
        cx.notify();
    }
}

/// Sort rank matching the server's list: pinned first (most recently pinned),
/// then newest activity.
fn session_rank(session: &SessionListItem) -> (bool, i64, i64) {
    (
        session.pinned_at.is_some(),
        session.pinned_at.unwrap_or(0),
        session.sort_timestamp(),
    )
}

#[derive(serde::Deserialize)]
struct MessagePayload {
    #[serde(rename = "sessionId")]
    session_id: String,
}

fn message_session_id(event: &BusEvent) -> Option<String> {
    let data = event.data.as_deref()?;
    serde_json::from_str::<MessagePayload>(data)
        .ok()
        .map(|payload| payload.session_id)
}
