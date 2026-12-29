//! Read and unread state of chats.

use gpui::Context;

use super::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// The window just came to the front: every chat on screen in any pane is
    /// in front of the user, so whatever finished while they were away is seen.
    ///
    /// Forced, not gated on the local list: right after a return the local copy
    /// is exactly what is stale (a run finished while away, the bus is still
    /// replaying), so asking it would skip the very chats that need reporting.
    /// The read call is idempotent. A chat that turns up unread later, in a
    /// background window, is reported when the window next comes to the front
    /// or its chat is opened.
    pub(crate) fn report_read_for_shown_chats(&mut self, cx: &mut Context<Self>) {
        if !self.is_window_active {
            return;
        }
        let shown: Vec<String> = self
            .workspace_root
            .leaves()
            .into_iter()
            .filter_map(|leaf| self.active_session_for_pane(&leaf.id))
            .collect();
        for session_id in shown {
            self.force_session_read(&session_id, cx);
        }
    }

    /// Tell the server this chat was shown, which clears its unread dot (and a
    /// lingering needs-attention) on every device. The local header is cleared
    /// first so the dot does not linger until the next list refresh, and the
    /// call is skipped for a chat already read, so reopening a quiet chat
    /// costs no request. Best-effort: a failed report only means the dot
    /// clears on the next refresh instead.
    pub(crate) fn report_session_read(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let needs_report = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .is_some_and(console_core::types::notification::needs_read_report);
        if !needs_report {
            return;
        }
        let is_running = self.running_sessions.contains_key(session_id);
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.unread = false;
                if session.status == "needs_attention" && !is_running {
                    session.status = "done".to_string();
                }
            }
        });
        super::macos_notifications::clear_for_session(session_id);
        self.refresh_dock_badge();
        cx.notify();

        let client = self.client_for_session(session_id);
        let session_id = session_id.to_string();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            if let Err(error) = client.sessions.mark_read(&session_id).await {
                log::warn!("mark read failed for {session_id}: {error}");
                // Put the dot back: with it cleared locally, the needs-report
                // gate would block every later retry until some other header
                // happened to replace the row.
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.update_sessions(|sessions| {
                                if let Some(session) =
                                    sessions.iter_mut().find(|session| session.id == session_id)
                                {
                                    session.unread = true;
                                }
                            });
                            this.refresh_dock_badge();
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
    }

    /// Report a read for a chat that just finished while on screen, after a
    /// short beat. The server writes the run's final status and its activity
    /// time slightly after the stream's end event, and a read that lands first
    /// would be overwritten by that activity and leave the chat unread.
    pub(crate) fn schedule_read_after_finish(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let session_id = session_id.to_string();
        cx.spawn(async move |entity, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        // Still on screen somewhere, in a focused window.
                        let still_viewing = this.is_window_active
                            && this.pane_showing_session(&session_id).is_some();
                        if still_viewing {
                            // The local header is stale: the list has not been
                            // refreshed since the run ended, so force the call.
                            this.force_session_read(&session_id, cx);
                        }
                    });
                }
            });
        })
        .detach();
    }

    /// Like [`Self::report_session_read`] but always calls the server: the
    /// local header may not know yet that the run just made the chat unread.
    pub(crate) fn force_session_read(&mut self, session_id: &str, cx: &mut Context<Self>) {
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.unread = false;
            }
        });
        super::macos_notifications::clear_for_session(session_id);
        self.refresh_dock_badge();
        cx.notify();
        let client = self.client_for_session(session_id);
        let session_id = session_id.to_string();
        cx.spawn(
            async move |entity, cx| match client.sessions.mark_read(&session_id).await {
                Ok(header) => {
                    cx.update(|cx| {
                        let Some(app) = entity.upgrade() else { return };
                        app.update(cx, |this, cx| {
                            let Some(env_id) = this.env_id_for_session(&session_id) else {
                                return;
                            };
                            match header {
                                Some(header) => this.upsert_session_header(&env_id, header, cx),
                                None => this.refresh_session_header(&env_id, &session_id, cx),
                            }
                        });
                    });
                }
                Err(error) => {
                    log::warn!("mark read failed for {session_id}: {error}");
                    cx.update(|cx| {
                        let Some(app) = entity.upgrade() else { return };
                        app.update(cx, |this, cx| {
                            // As in report_session_read: a locally cleared dot
                            // would block the next trigger from retrying.
                            this.update_sessions(|sessions| {
                                if let Some(session) =
                                    sessions.iter_mut().find(|session| session.id == session_id)
                                {
                                    session.unread = true;
                                }
                            });
                            this.refresh_dock_badge();
                            cx.notify();
                        });
                    });
                }
            },
        )
        .detach();
    }

    /// The row menu's read-state entry: clears an unread chat, or brings the
    /// dot back on a read one.
    pub(crate) fn toggle_session_read(&mut self, session_id: String, cx: &mut Context<Self>) {
        let unread = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .is_some_and(|session| session.unread);
        if unread {
            self.report_session_read(&session_id, cx);
        } else {
            self.mark_session_unread(session_id, cx);
        }
    }

    /// Make a read chat unread again ("Mark as unread" in the row menu). The
    /// dot appears at once; a server refusal (a running or settled chat)
    /// rolls it back and shows the reason.
    pub(crate) fn mark_session_unread(&mut self, session_id: String, cx: &mut Context<Self>) {
        let Some(already_unread) = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .map(|session| session.unread)
        else {
            return;
        };
        if already_unread {
            return;
        }
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.unread = true;
            }
        });
        self.refresh_dock_badge();
        cx.notify();

        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            if let Err(error) = client.sessions.mark_unread(&session_id).await {
                let message = format!("Unable to mark as unread: {error}");
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.update_sessions(|sessions| {
                                if let Some(session) =
                                    sessions.iter_mut().find(|session| session.id == session_id)
                                {
                                    session.unread = false;
                                }
                            });
                            this.refresh_dock_badge();
                            this.set_error_for_session(&session_id, message, cx)
                        });
                    }
                });
            }
        })
        .detach();
    }
}
