use super::ConsoleDesktopApp;
use gpui::Context;

impl ConsoleDesktopApp {
    /// The deleted chats of the server the settings pages show. A reply from a
    /// server the user has since left is dropped, so the trash never shows
    /// another server's chats under the current one's name.
    pub fn refresh_deleted_sessions(&mut self, cx: &mut Context<Self>) {
        let server = self.settings_server_id();
        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let Ok(list) = client.sessions.list_deleted(None).await else {
                return;
            };
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if this.settings_still_shows(&server) {
                            this.deleted_sessions = list;
                            cx.notify();
                        }
                    });
                }
            });
        })
        .detach();
    }

    pub fn restore_deleted_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client_for_selected_server();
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
        let client = self.client_for_selected_server();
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
