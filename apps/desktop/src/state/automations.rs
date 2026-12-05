//! Live automation and webhook subscription state fed by the server event bus.

use std::collections::HashSet;

use console_core::{Automation, AutomationEvent, WebhookEvent, WebhookSubscription};
use gpui::Context;

use super::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    pub(crate) fn apply_automation_event(&mut self, server_id: &str, ev: AutomationEvent) {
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

    pub(crate) fn apply_webhook_event(&mut self, server_id: &str, ev: WebhookEvent) {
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
