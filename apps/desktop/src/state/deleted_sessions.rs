use super::ConsoleDesktopApp;
use gpui::Context;

impl ConsoleDesktopApp {
    /// The deleted chats of the server the settings pages show. A reply from a
    /// server the user has since left is dropped, so the trash never shows
    /// another server's chats under the current one's name.
    pub fn refresh_deleted_sessions(&mut self, cx: &mut Context<Self>) {
        let server = self.settings_server_id();
        if let Some(server) = &server {
            self.refresh_chat_moves(server, cx);
        }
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

    /// Which of the listed chats moved to another server, and to which one.
    pub(crate) fn moved_deleted_chats(&self) -> std::collections::HashMap<String, String> {
        self.settings_server_id()
            .map(|server| self.chat_moves.moved_names(&server))
            .unwrap_or_default()
    }

    pub(crate) fn open_moved_deleted_chat(
        &mut self,
        session_id: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let moved = self
            .settings_server_id()
            .and_then(|server| self.chat_moves.moved_on(&server, session_id).cloned());
        if let Some(moved) = moved {
            self.close_settings(window, cx);
            self.open_moved_chat(moved, cx);
        }
    }

    pub fn restore_deleted_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client.sessions.restore(&session_id).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.finish_trash_change(result, "Unable to restore the chat", cx)
                    });
                }
            });
        })
        .detach();
    }

    pub fn permanent_delete_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client.sessions.permanent_delete(&session_id).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if result.is_ok() {
                            // The chat is gone for good, so its remembered
                            // position is dropped with it.
                            this.forget_transcript_scroll_position(&session_id, cx);
                        }
                        this.finish_trash_change(result, "Unable to delete the chat", cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Restore every listed chat. One request: the server works through the
    /// list even if this window closes.
    pub fn restore_all_deleted_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(ids) = self.begin_emptying_trash(cx) else {
            return;
        };
        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client.sessions.restore_all(&ids).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.emptying_trash = false;
                        this.finish_trash_change(result, "Unable to restore every chat", cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Permanently delete every listed chat, like
    /// [`Self::restore_all_deleted_sessions`].
    pub fn permanent_delete_all_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(ids) = self.begin_emptying_trash(cx) else {
            return;
        };
        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let result = client.sessions.permanent_delete_all(&ids).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.emptying_trash = false;
                        if result.is_ok() {
                            for id in &ids {
                                this.forget_transcript_scroll_position(id, cx);
                            }
                        }
                        this.finish_trash_change(result, "Unable to delete every chat", cx);
                    });
                }
            });
        })
        .detach();
    }

    /// The listed ids, or `None` when there is nothing to do or it is already
    /// being done.
    fn begin_emptying_trash(&mut self, cx: &mut Context<Self>) -> Option<Vec<String>> {
        if self.emptying_trash || self.deleted_sessions.is_empty() {
            return None;
        }
        self.emptying_trash = true;
        self.trash_error = None;
        cx.notify();
        Some(self.deleted_sessions.iter().map(|s| s.id.clone()).collect())
    }

    fn finish_trash_change<E: std::fmt::Display>(
        &mut self,
        result: Result<(), E>,
        failure: &str,
        cx: &mut Context<Self>,
    ) {
        self.trash_error = result.err().map(|error| format!("{failure}: {error}"));
        self.refresh_deleted_sessions(cx);
        self.load_sessions(cx);
        crate::window::broadcast_settings_refresh(cx);
        cx.notify();
    }
}
