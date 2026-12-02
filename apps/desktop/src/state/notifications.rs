use futures_util::StreamExt;
use gpui::{Context, Task};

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
            let click_entity = entity.clone();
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

        self.sync_notification_streams(cx);
    }

    /// Keep one notification stream open per server, so a chat finishing on a
    /// server that is not the active one still raises its banner. A stream is
    /// replaced when its server's address changes and dropped when the server
    /// is removed.
    pub(crate) fn sync_notification_streams(&mut self, cx: &mut Context<Self>) {
        let wanted: std::collections::HashMap<String, String> = self
            .environments
            .iter()
            .map(|e| (e.id.clone(), e.url.clone()))
            .collect();
        self.notification_streams
            .retain(|id, (url, _)| wanted.get(id) == Some(url));
        for (env_id, url) in wanted {
            if self.notification_streams.contains_key(&env_id) {
                continue;
            }
            let task = self.spawn_notification_stream(env_id.clone(), url.clone(), cx);
            self.notification_streams.insert(env_id, (url, task));
        }
    }

    fn spawn_notification_stream(
        &self,
        env_id: String,
        url: String,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let transport = self.transport;
        cx.spawn(async move |entity, cx| {
            loop {
                let client = super::environments::client_for_env(&env_id, &url).await;
                match transport.watch_notifications(&client).await {
                    Ok(mut stream) => {
                        // Pushes sent while the stream was down are gone; the
                        // server kept the latest set, so ask for it.
                        let _ = cx.update(|cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, cx| {
                                    if this.is_env_active(&env_id) {
                                        this.reload_open_suggestions(cx);
                                    } else {
                                        this.load_environment_sessions(env_id.clone(), cx);
                                    }
                                });
                            }
                        });
                        while let Some(event_res) = stream.next().await {
                            if let Ok(event) = event_res {
                                let _ = cx.update(|cx| {
                                    if let Some(app) = entity.upgrade() {
                                        app.update(cx, |this, cx| {
                                            this.handle_notification_event(&env_id, event, cx);
                                        });
                                    }
                                });
                            }
                        }
                    }
                    Err(err) => {
                        log::debug!("Notification stream for {env_id} reconnecting: {err}");
                    }
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(3))
                    .await;
            }
        })
    }

    /// One event from one server's stream. Signals that act on an open chat
    /// only apply to the active server, whose chats are the ones open here.
    fn handle_notification_event(
        &mut self,
        env_id: &str,
        event: NotificationEvent,
        cx: &mut Context<Self>,
    ) {
        let is_active = self.is_env_active(env_id);
        let session_id = event.session_id.clone();
        match event.kind.as_str() {
            "resumed" => {
                // An idle session woke itself for finished background work. Its
                // old run stream has ended, so re-attach to the new run. Wait
                // briefly so the old run's sessionEnd lands first.
                if !is_active {
                    return;
                }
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
                if is_active {
                    self.set_suggestions(&session_id, event.items.clone(), cx);
                }
            }
            "read_state" => {
                // Another device (or this one) read or unread a chat. Refresh
                // that server's headers so the dot and the Dock badge follow
                // without waiting for the poll. Cheap: one list request.
                if is_active {
                    self.load_sessions(cx);
                } else {
                    self.load_environment_sessions(env_id.to_string(), cx);
                }
            }
            "session_deleted" => {
                // The chat was deleted (here, on another device, or by the
                // retention sweep). Its row, tabs and cached state go with it.
                if session_id.is_empty() {
                    return;
                }
                if is_active {
                    if self.sessions.iter().any(|s| s.id == session_id) {
                        super::types::rc_slice_edit(&mut self.sessions, |v| {
                            v.retain(|s| s.id != session_id)
                        });
                        self.close_session_chat_tabs(&session_id, cx);
                    }
                    self.wake_records.remove(&session_id);
                } else if let Some(list) = self.sessions_by_env.get_mut(env_id) {
                    super::types::rc_slice_edit(list, |v| v.retain(|s| s.id != session_id));
                }
                self.forget_session_caches(env_id, &session_id);
                self.refresh_dock_badge();
                cx.notify();
            }
            "background_work" => {
                // Background shell status changed: refresh the session's work
                // list so the shell pill updates immediately.
                if is_active && !session_id.is_empty() {
                    self.load_background_work(session_id.clone(), cx);
                }
            }
            _ => self.show_session_banner(env_id, is_active, event, cx),
        }
    }

    fn show_session_banner(
        &mut self,
        env_id: &str,
        is_active: bool,
        event: NotificationEvent,
        cx: &mut Context<Self>,
    ) {
        let session_id = event.session_id.clone();
        let title = normalize_notification_title(&event.title);
        let subtitle = event.subtitle.clone();
        let body = event.body.clone();
        // A banner click must find its server even for a chat the sidebar has
        // not listed yet, and a chat that just finished should show up there.
        self.session_env_hint
            .insert(session_id.clone(), env_id.to_string());
        if is_active {
            self.refresh_active_session_branches(true, cx);
        } else {
            self.load_environment_sessions(env_id.to_string(), cx);
        }
        // Suppress the banner when the user is already viewing this session and
        // the window is active: silent in-app update, matching mobile. A chat on
        // another server cannot be the one in front of the user. If the window
        // is in the background, notify even for the active tab. The same
        // identifier replaces the previous banner instead of stacking.
        let viewing = if is_active && self.is_window_active {
            self.active_pane_id
                .as_deref()
                .and_then(|pane| self.active_session_for_pane(pane))
        } else {
            None
        };
        match decide_notification(viewing.as_deref(), &session_id) {
            NotificationDecision::SuppressViewing => {
                #[cfg(target_os = "macos")]
                macos_notifications::clear_for_session(&session_id);
                #[cfg(not(target_os = "macos"))]
                cx.dismiss_system_notification(&notification_ident(&session_id));
            }
            NotificationDecision::Notify => {
                #[cfg(target_os = "macos")]
                macos_notifications::notify_session(&session_id, &title, &subtitle, &body);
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
                        tag: notification_ident(&session_id).into(),
                        title: title.into(),
                        body: full_body.into(),
                        actions: Vec::new(),
                    });
                }
            }
            NotificationDecision::SkipEmpty => {}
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
