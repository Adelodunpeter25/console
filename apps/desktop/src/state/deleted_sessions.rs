use super::ConsoleDesktopApp;
use gpui::Context;

impl ConsoleDesktopApp {
    /// Every server's deleted chats, merged. Each chat's owner is remembered so
    /// restoring or deleting it for good reaches the right server. One server
    /// being down does not hide the others' chats.
    pub fn refresh_deleted_sessions(&mut self, cx: &mut Context<Self>) {
        let servers: Vec<(String, console_core::ConsoleClient)> = self
            .environments
            .iter()
            .map(|env| (env.id.clone(), self.client_for_server(&env.id)))
            .collect();
        cx.spawn(async move |entity, cx| {
            let mut merged = Vec::new();
            let mut owners = Vec::new();
            for (server_id, client) in servers {
                if let Ok(list) = client.sessions.list_deleted(None).await {
                    for session in list {
                        owners.push((session.id.clone(), server_id.clone()));
                        merged.push(session);
                    }
                }
            }
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        for (session_id, server_id) in owners {
                            this.session_env_hint.insert(session_id, server_id);
                        }
                        this.deleted_sessions = merged;
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    pub fn restore_deleted_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client_for_session(&session_id);
        cx.spawn(async move |entity, cx| {
            if client.sessions.restore(&session_id).await.is_ok() {
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.refresh_deleted_sessions(cx);
                            this.load_sessions(cx);
                            crate::window::broadcast_settings_refresh(cx);
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
    }

    pub fn permanent_delete_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client_for_session(&session_id);
        cx.spawn(async move |entity, cx| {
            if client.sessions.permanent_delete(&session_id).await.is_ok() {
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            // The chat is gone for good, so its remembered
                            // position is dropped with it.
                            this.forget_transcript_scroll_position(&session_id, cx);
                            this.refresh_deleted_sessions(cx);
                            crate::window::broadcast_settings_refresh(cx);
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
    }
}
