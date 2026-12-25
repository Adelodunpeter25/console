use gpui::Context;

use console_core::types::NotificationEvent;
use console_core::types::notification::{
    NotificationDecision, decide_notification, normalize_notification_title,
};
#[cfg(not(target_os = "macos"))]
use console_core::types::notification::{notification_ident, parse_session_id_from_ident};

use super::ConsoleDesktopApp;
#[cfg(target_os = "macos")]
use super::macos_notifications;

impl ConsoleDesktopApp {
    pub fn init_notifications(&mut self, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();

        #[cfg(target_os = "macos")]
        {
            // Native center delegate + authorization. Clicks arrive as session ids.
            let mut click_rx = macos_notifications::ensure_initialized();
            let click_entity = entity.clone();

            // Banner clicks → focus app + open the session + clear its banner.
            cx.spawn(async move |_entity, cx| {
                while let Some(session_id) = click_rx.recv().await {
                    macos_notifications::clear_for_session(&session_id);
                    // A banner about the server has no chat to open.
                    if session_id.is_empty() {
                        continue;
                    }
                    let _ = cx.update(|cx| {
                        if let Some(app) = click_entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.open_session_across_environments(session_id, cx);
                            });
                        }
                    });
                }
            })
            .detach();
        }

        #[cfg(not(target_os = "macos"))]
        {
            let click_entity = entity;
            cx.on_system_notification_response(move |response, cx| {
                if let Some(session_id) = parse_session_id_from_ident(&response.tag)
                    && let Some(app) = click_entity.upgrade()
                {
                    app.update(cx, |this, cx| {
                        this.open_session_across_environments(session_id, cx);
                    });
                }
            });
        }
    }

    /// One event from one server's bus. Every server's chats are held the
    /// same way, so an event acts on its chat whichever server sent it.
    pub(crate) fn handle_notification_event(
        &mut self,
        env_id: &str,
        event: NotificationEvent,
        cx: &mut Context<Self>,
    ) {
        let session_id = event.session_id.clone();
        match event.kind.as_str() {
            "resumed" => {
                // An idle session woke itself for finished background work. Its
                // old run stream has ended, so re-attach to the new run. Wait
                // briefly so the old run's sessionEnd lands first.
                let wake_message = event.body.clone();
                let resumed_at = chrono::Utc::now().timestamp();
                cx.spawn(async move |entity, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(400))
                        .await;
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.attach_resumed_session(
                                    &session_id,
                                    &wake_message,
                                    resumed_at,
                                    cx,
                                );
                            });
                        }
                    });
                })
                .detach();
            }
            "suggestions" => {
                // Chips for the chat that just finished. Dropped if the chat
                // started working again before they arrived.
                self.set_suggestions(&session_id, event.items.clone(), cx);
            }
            "read_state" => {
                // Another device (or this one) read or unread a chat: the dot
                // and the Dock badge follow its header.
                self.refresh_notified_session(env_id, &session_id, cx);
            }
            "session_deleted" => {
                // The chat was deleted (here, on another device, or by the
                // retention sweep). Its row, tabs and cached state go with it.
                if session_id.is_empty() {
                    return;
                }
                // The same for every server: the row goes, and so do the chat's tabs
                // wherever its desk is.
                if self.sessions_iter().any(|s| s.id == session_id) {
                    self.edit_all_sessions(|v| v.retain(|s| s.id != session_id));
                    self.close_session_chat_tabs(&session_id, cx);
                }
                self.wake_records.remove(&session_id);
                self.forget_session_caches(env_id, &session_id);
                self.refresh_dock_badge();
                cx.notify();
            }
            "server_updating" => {
                // The server is restarting on a new build; the reconnect that
                // follows is expected. In-app only: a system banner here would
                // have no chat to open.
                self.set_error(event.body.clone(), cx);
            }
            "server_crashed" => {
                // Nobody may be looking when the server comes back, and the
                // in-app banner is gone in seconds, so a background window
                // gets a system one. It belongs to no chat.
                if self.is_window_active {
                    self.set_error(event.body, cx);
                } else {
                    let title = normalize_notification_title(&event.title);
                    Self::post_system_banner("", title, String::new(), event.body, cx);
                }
            }
            "browser_tabs" => {
                // Silent: the chat's agent browser tabs changed. Refresh
                // once so the Watch Browser pill follows without polling.
                if !session_id.is_empty() {
                    self.refresh_agent_browser_tabs(&session_id, cx);
                }
            }
            "background_work" => {
                // Background shell status changed: refresh the session's work
                // list so the shell pill updates immediately.
                if !session_id.is_empty() {
                    self.load_background_work(session_id.clone(), cx);
                }
            }
            _ => self.show_session_banner(env_id, event, cx),
        }
    }

    /// Bring the chat a notification is about up to date, unless this server
    /// already sent the header on the bus.
    fn refresh_notified_session(&mut self, env_id: &str, session_id: &str, cx: &mut Context<Self>) {
        if session_id.is_empty() {
            self.load_environment_sessions(env_id.to_string(), cx);
        } else if !self.bus_header_servers.contains(env_id) {
            self.refresh_session_header(env_id, session_id, cx);
        }
    }

    fn show_session_banner(
        &mut self,
        env_id: &str,
        event: NotificationEvent,
        cx: &mut Context<Self>,
    ) {
        let session_id = event.session_id.clone();
        let title = normalize_notification_title(&event.title);
        let subtitle = event.subtitle.clone();
        let body = event.body;
        // A banner click must find its server even for a chat the sidebar has
        // not listed yet, and a chat that just finished should show up there.
        self.record_chat_server(&session_id, env_id);
        self.refresh_notified_session(env_id, &session_id, cx);
        // A focused window never posts a banner, for any chat: the sidebar
        // refresh above is the in-app update. Only a background window notifies.
        // The same identifier replaces the previous banner instead of stacking.
        if self.is_window_active {
            #[cfg(target_os = "macos")]
            macos_notifications::clear_for_session(&session_id);
            #[cfg(not(target_os = "macos"))]
            cx.dismiss_system_notification(&notification_ident(&session_id))
                .detach();
            return;
        }
        match decide_notification(None, &session_id) {
            NotificationDecision::SuppressViewing => {}
            NotificationDecision::Notify => {
                Self::post_system_banner(&session_id, title, subtitle, body, cx);
            }
            NotificationDecision::SkipEmpty => {}
        }
    }

    fn post_system_banner(
        session_id: &str,
        title: String,
        subtitle: String,
        body: String,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "macos")]
        {
            let _ = cx;
            macos_notifications::notify_session(session_id, &title, &subtitle, &body);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let full_body = if subtitle.is_empty() {
                body
            } else if body.is_empty() {
                subtitle
            } else {
                format!("{subtitle}\n{body}")
            };
            cx.show_system_notification(gpui::SystemNotification {
                tag: notification_ident(session_id).into(),
                title: title.into(),
                body: full_body.into(),
                actions: Vec::new(),
            });
        }
    }

    /// Re-attach every pane showing `session_id` to its freshly woken run.
    fn attach_resumed_session(
        &mut self,
        session_id: &str,
        wake_message: &str,
        resumed_at: i64,
        cx: &mut Context<Self>,
    ) {
        if session_id.is_empty() {
            return;
        }
        let is_background_wake = !wake_message.is_empty()
            && wake_message != "Scheduled automation running"
            && wake_message != "Webhook event received";
        if is_background_wake {
            let records = self.wake_records.entry(session_id.to_string()).or_default();
            let already_recorded = records
                .last()
                .is_some_and(|record| record.at >= resumed_at - 5);
            if !already_recorded {
                records.push(console_core::WakeRecord {
                    message: wake_message.to_string(),
                    at: resumed_at,
                });
                if records.len() > 16 {
                    let excess = records.len() - 16;
                    records.drain(..excess);
                }
            }
        }
        if self.is_session_running(session_id) {
            return;
        }
        // The wake turn just started: seed timers from the recorded
        // backgroundWorkContinue / resumed receipt time, not the original prompt.
        let wake_at = self
            .wake_records
            .get(session_id)
            .and_then(|records| records.last())
            .map(|record| record.at);
        let pane = self
            .workspace_root
            .leaves()
            .into_iter()
            .map(|leaf| leaf.id.clone())
            .find(|id| self.active_session_for_pane(id).as_deref() == Some(session_id));
        let Some(pane_id) = pane else { return };

        // The backgroundWorkContinue frame is broadcast once at wake time; a
        // client that missed it (old run stream ended) never sees it again
        // because attach passes no `since`. Push the transcript boundary here
        // unless the live handler already did.
        let boundary = self
            .wake_records
            .get(session_id)
            .and_then(|records| records.last())
            .filter(|record| {
                record.at
                    > self
                        .wake_boundary_pushed_at
                        .get(session_id)
                        .copied()
                        .unwrap_or(i64::MIN)
            })
            .map(|record| (record.message.clone(), record.at));
        if let Some((message, at)) = boundary {
            self.wake_boundary_pushed_at
                .insert(session_id.to_string(), at);
            self.transcript_for_pane(&pane_id).update(cx, |t, cx| {
                t.push_run_boundary(message, at, cx);
            });
        }
        self.attach_session_run_for_pane(pane_id, session_id.to_string(), wake_at, cx);
    }
}
