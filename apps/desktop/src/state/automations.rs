//! Live automation and webhook subscription state fed by SSE streams, one
//! stream pair per server.

use std::collections::HashSet;

use console_core::{
    Automation, AutomationEvent, AutomationStreamEvent, WebhookEvent, WebhookStreamEvent,
    WebhookSubscription,
};
use gpui::{Context, Task};

use super::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// One reconnecting automation stream for a server. The caller keeps the
    /// task; dropping it stops the stream.
    pub(crate) fn spawn_automation_stream(
        &self,
        server_id: String,
        url: String,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let transport = self.transport;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            use futures_util::StreamExt;
            loop {
                let client = super::environments::client_for_env(&server_id, &url).await;
                match transport.watch_automations(&client, None).await {
                    Ok(mut stream) => {
                        while let Some(Ok(item)) = stream.next().await {
                            let _ = cx.update(|cx| {
                                if let Some(app) = entity.upgrade() {
                                    app.update(cx, |this, cx| {
                                        match item {
                                            AutomationStreamEvent::Snapshot(list) => {
                                                this.automations_by_server
                                                    .insert(server_id.clone(), list);
                                            }
                                            AutomationStreamEvent::Event(ev) => {
                                                this.apply_automation_event(&server_id, *ev);
                                            }
                                        }
                                        cx.notify();
                                    });
                                }
                            });
                        }
                    }
                    Err(error) => {
                        log::debug!("Automation stream for {server_id} reconnecting: {error}")
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        })
    }

    /// One reconnecting webhook stream for a server.
    pub(crate) fn spawn_webhook_stream(
        &self,
        server_id: String,
        url: String,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let transport = self.transport;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            use futures_util::StreamExt;
            loop {
                let client = super::environments::client_for_env(&server_id, &url).await;
                match transport.watch_webhooks(&client, None).await {
                    Ok(mut stream) => {
                        while let Some(Ok(item)) = stream.next().await {
                            let _ = cx.update(|cx| {
                                if let Some(app) = entity.upgrade() {
                                    app.update(cx, |this, cx| {
                                        match item {
                                            WebhookStreamEvent::Snapshot(list) => {
                                                this.webhooks_by_server
                                                    .insert(server_id.clone(), list);
                                            }
                                            WebhookStreamEvent::Event(ev) => {
                                                this.apply_webhook_event(&server_id, *ev);
                                            }
                                        }
                                        cx.notify();
                                    });
                                }
                            });
                        }
                    }
                    Err(error) => {
                        log::debug!("Webhook stream for {server_id} reconnecting: {error}")
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        })
    }

    /// Open, replace or close this server's streams so exactly the saved
    /// servers have one, each at its current address. Called at startup and
    /// whenever a server is added, removed or re-addressed.
    pub(crate) fn sync_server_streams(&mut self, cx: &mut Context<Self>) {
        let wanted: std::collections::HashMap<String, String> = self
            .environments
            .iter()
            .map(|e| (e.id.clone(), e.url.clone()))
            .collect();
        self.port_streams
            .retain(|id, (url, _)| wanted.get(id) == Some(url));
        self.automation_streams
            .retain(|id, (url, _)| wanted.get(id) == Some(url));
        self.webhook_streams
            .retain(|id, (url, _)| wanted.get(id) == Some(url));
        // What a gone or re-pointed server left behind is not shown any more.
        self.forwarded_ports_by_server
            .retain(|id, _| self.port_streams.contains_key(id));
        self.automations_by_server
            .retain(|id, _| self.automation_streams.contains_key(id));
        self.webhooks_by_server
            .retain(|id, _| self.webhook_streams.contains_key(id));
        for (id, url) in wanted {
            if !self.port_streams.contains_key(&id) {
                let task = self.spawn_port_stream(id.clone(), url.clone(), cx);
                self.port_streams.insert(id.clone(), (url.clone(), task));
            }
            if !self.automation_streams.contains_key(&id) {
                let task = self.spawn_automation_stream(id.clone(), url.clone(), cx);
                self.automation_streams
                    .insert(id.clone(), (url.clone(), task));
            }
            if !self.webhook_streams.contains_key(&id) {
                let task = self.spawn_webhook_stream(id.clone(), url.clone(), cx);
                self.webhook_streams.insert(id, (url, task));
            }
        }
    }

    fn apply_automation_event(&mut self, server_id: &str, ev: AutomationEvent) {
        let list = self
            .automations_by_server
            .entry(server_id.to_string())
            .or_default();
        if ev.event_type == "deleted"
            || (ev.event_type == "fired"
                && ev.automation.as_ref().is_some_and(|a| a.status == "done"))
        {
            if let Some(id) = ev
                .id
                .as_deref()
                .or(ev.automation.as_ref().map(|a| a.id.as_str()))
            {
                list.retain(|a| a.id != id);
            }
            return;
        }
        if let Some(auto) = ev.automation {
            if let Some(existing) = list.iter_mut().find(|a| a.id == auto.id) {
                *existing = auto;
            } else {
                list.push(auto);
            }
        }
    }

    fn apply_webhook_event(&mut self, server_id: &str, ev: WebhookEvent) {
        let list = self
            .webhooks_by_server
            .entry(server_id.to_string())
            .or_default();
        if ev.event_type == "deleted"
            || (ev.event_type == "fired"
                && ev.subscription.as_ref().is_some_and(|s| s.status == "done"))
        {
            if let Some(id) = ev
                .id
                .as_deref()
                .or(ev.subscription.as_ref().map(|s| s.id.as_str()))
            {
                list.retain(|w| w.id != id);
            }
            return;
        }
        if let Some(sub) = ev.subscription {
            if let Some(existing) = list.iter_mut().find(|w| w.id == sub.id) {
                *existing = sub;
            } else {
                list.push(sub);
            }
        }
    }

    fn all_automations(&self) -> impl Iterator<Item = &Automation> {
        self.automations_by_server.values().flatten()
    }

    fn all_webhooks(&self) -> impl Iterator<Item = &WebhookSubscription> {
        self.webhooks_by_server.values().flatten()
    }

    pub fn automations_for_session(&self, session_id: &str) -> Vec<Automation> {
        self.all_automations()
            .filter(|a| a.session_id == session_id && a.status != "done")
            .cloned()
            .collect()
    }

    pub fn webhooks_for_session(&self, session_id: &str) -> Vec<WebhookSubscription> {
        self.all_webhooks()
            .filter(|w| w.session_id == session_id && w.status != "done" && w.status != "expired")
            .cloned()
            .collect()
    }

    pub fn scheduled_session_sets(&self) -> (HashSet<String>, HashSet<String>) {
        let autos = self
            .all_automations()
            .filter(|a| a.status == "active" || a.status == "paused")
            .map(|a| a.session_id.clone())
            .collect();
        let hooks = self
            .all_webhooks()
            .filter(|w| w.status == "active")
            .map(|w| w.session_id.clone())
            .collect();
        (autos, hooks)
    }

    /// The server an automation lives on, found by its id.
    fn server_of_automation(&self, id: &str) -> Option<String> {
        self.automations_by_server
            .iter()
            .find(|(_, list)| list.iter().any(|a| a.id == id))
            .map(|(server, _)| server.clone())
    }

    fn server_of_webhook(&self, id: &str) -> Option<String> {
        self.webhooks_by_server
            .iter()
            .find(|(_, list)| list.iter().any(|w| w.id == id))
            .map(|(server, _)| server.clone())
    }

    pub fn pause_automation(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_of_automation(&id) else {
            return;
        };
        let client = self.client_for_server(&server_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            if let Ok(updated) = client.automations.pause(&id).await {
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.apply_automation_event(
                                &server_id,
                                AutomationEvent {
                                    event_type: "paused".to_string(),
                                    automation: Some(updated),
                                    id: Some(id),
                                    session_id: None,
                                },
                            );
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
    }

    pub fn resume_automation(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_of_automation(&id) else {
            return;
        };
        let client = self.client_for_server(&server_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            if let Ok(updated) = client.automations.resume(&id).await {
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.apply_automation_event(
                                &server_id,
                                AutomationEvent {
                                    event_type: "resumed".to_string(),
                                    automation: Some(updated),
                                    id: Some(id),
                                    session_id: None,
                                },
                            );
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
    }

    pub fn delete_automation(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_of_automation(&id) else {
            return;
        };
        let client = self.client_for_server(&server_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            if client.automations.delete(&id).await.is_ok() {
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            if let Some(list) = this.automations_by_server.get_mut(&server_id) {
                                list.retain(|a| a.id != id);
                            }
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
    }

    pub fn delete_webhook(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(server_id) = self.server_of_webhook(&id) else {
            return;
        };
        let client = self.client_for_server(&server_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            if client.webhooks.delete(&id).await.is_ok() {
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            if let Some(list) = this.webhooks_by_server.get_mut(&server_id) {
                                list.retain(|w| w.id != id);
                            }
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
    }
}
