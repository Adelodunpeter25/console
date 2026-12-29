//! Things done to a chat from its row or a shortcut: rename, pin, settle, snooze, delete and fork.

use console_core::{ProjectInfoExt, SessionHeaderExt, UpdateSessionDto};
use gpui::{Context, Window};

use super::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    pub(crate) fn begin_session_rename(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(title) = self
            .find_session(&session_id)
            .map(|session| session.display_title().to_string())
        else {
            return;
        };

        self.session_rename_id = Some(session_id);
        self.session_rename_input.update(cx, |input, cx| {
            input.set_content(title, cx);
            input.select_all_text(cx);
        });
        let focus = self.session_rename_input.read(cx).focus();
        window.on_next_frame(move |window, cx| window.focus(&focus, cx));
        cx.notify();
    }

    pub(crate) fn cancel_session_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session_rename_id.take().is_some() {
            let focus = self.active_composer_input().read(cx).focus();
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    pub(crate) fn commit_session_rename(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.session_rename_id.take() else {
            return;
        };
        let title = self
            .session_rename_input
            .read(cx)
            .content()
            .trim()
            .to_owned();
        if title.is_empty() {
            cx.notify();
            return;
        }
        let Some(current_title) = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .map(|session| session.title.as_str())
        else {
            return;
        };
        if current_title == title {
            cx.notify();
            return;
        }
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.title = title.clone();
            }
        });
        console_ui::workspace::ops::rename_tabs(
            &mut self.workspace_root,
            |tab| {
                matches!(tab, console_core::WorkspaceTabConfig::Chat { session_id: tab_session_id, .. }
                    if tab_session_id == &session_id)
            },
            title.clone(),
        );
        for root in self.project_workspace_roots.values_mut() {
            console_ui::workspace::ops::rename_tabs(
                root,
                |tab| {
                    matches!(tab, console_core::WorkspaceTabConfig::Chat { session_id: tab_session_id, .. }
                        if tab_session_id == &session_id)
                },
                title.clone(),
            );
        }
        cx.notify();

        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            if let Err(error) = client
                .sessions
                .update(
                    &session_id,
                    UpdateSessionDto {
                        title: Some(title),
                        cwd: None,
                        project_id: None,
                        model_id: None,
                        provider: None,
                        approval_mode: None,
                        thinking_level: None,
                        pinned: None,
                    },
                )
                .await
            {
                let message = format!("Unable to rename session: {error}");
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.set_error_for_session(&session_id, message, cx)
                        });
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn toggle_pin_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let Some(current) = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .map(|session| session.pinned_at.is_some())
        else {
            return;
        };
        let pinned = !current;
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.pinned_at = if pinned {
                    Some(chrono::Utc::now().timestamp_millis())
                } else {
                    None
                };
                // Pinned and settled/snoozed are mutually exclusive.
                if pinned {
                    session.settled_at = None;
                    session.snoozed_until = None;
                }
            }
        });
        cx.notify();

        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            match client
                .sessions
                .update(
                    &session_id,
                    UpdateSessionDto {
                        title: None,
                        cwd: None,
                        project_id: None,
                        model_id: None,
                        provider: None,
                        approval_mode: None,
                        thinking_level: None,
                        pinned: Some(pinned),
                    },
                )
                .await
            {
                Ok(header) => {
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.update_sessions(|sessions| {
                                    if let Some(session) =
                                        sessions.iter_mut().find(|session| session.id == session_id)
                                    {
                                        session.pinned_at = header.pinned_at;
                                        session.settled_at = header.settled_at;
                                        session.snoozed_until = header.snoozed_until;
                                    }
                                });
                                cx.notify();
                            });
                        }
                    });
                }
                Err(error) => {
                    let message = format!("Unable to update pin: {error}");
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.set_error_for_session(&session_id, message, cx)
                            });
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Settle a chat (optimistic, like the pin toggle). The server refuses
    /// while a run is in flight or a prompt is queued; the local mark rolls
    /// back and the server's message shows on the error banner.
    pub(crate) fn settle_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.set_settled(session_id, true, cx);
    }

    /// Bring a settled chat back to active. Unsettling has no busy limit.
    pub(crate) fn unsettle_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.set_settled(session_id, false, cx);
    }

    /// Snooze a chat until an absolute deadline (optimistic, like settle).
    /// The server refuses a running, queued, or settled chat; the local mark
    /// rolls back and the server's message shows on the error banner.
    pub(crate) fn open_snooze_custom(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = cx.entity().downgrade();
        self.snooze_custom_panel
            .update(cx, |panel, cx| panel.open(session_id, app, window, cx));
    }

    pub(crate) fn snooze_session(
        &mut self,
        session_id: String,
        until_ms: i64,
        cx: &mut Context<Self>,
    ) {
        let Some(previous) = self
            .sessions_iter()
            .find(|s| s.id == session_id)
            .map(|s| (s.snoozed_until, s.settled_at, s.pinned_at))
        else {
            return;
        };
        self.update_sessions(|sessions| {
            if let Some(s) = sessions.iter_mut().find(|s| s.id == session_id) {
                s.snoozed_until = Some(until_ms);
                s.settled_at = None;
                s.pinned_at = None;
            }
        });
        self.refresh_dock_badge();
        cx.notify();
        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        let sid = session_id.clone();
        cx.spawn(
            async move |_e, cx| match client.sessions.snooze(&sid, until_ms).await {
                Ok(()) => {
                    let _ = cx.update(|cx| {
                        if let Some(a) = entity.upgrade() {
                            a.update(cx, |this, cx| {
                                this.refresh_dock_badge();
                                cx.notify();
                            });
                        }
                    });
                }
                Err(error) => {
                    let msg = format!("Unable to snooze the session: {error}");
                    let _ = cx.update(|cx| {
                        if let Some(a) = entity.upgrade() {
                            a.update(cx, |this, cx| {
                                this.update_sessions(|sessions| {
                                    if let Some(s) = sessions.iter_mut().find(|s| s.id == sid) {
                                        s.snoozed_until = previous.0;
                                        s.settled_at = previous.1;
                                        s.pinned_at = previous.2;
                                    }
                                });
                                this.refresh_dock_badge();
                                this.set_error_for_session(&sid, msg, cx);
                                cx.notify();
                            });
                        }
                    });
                }
            },
        )
        .detach();
    }

    /// Bring a snoozed chat back now (optimistic, like unsettle).
    pub(crate) fn unsnooze_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let Some(previous) = self
            .sessions_iter()
            .find(|s| s.id == session_id)
            .map(|s| s.snoozed_until)
        else {
            return;
        };
        self.update_sessions(|sessions| {
            if let Some(s) = sessions.iter_mut().find(|s| s.id == session_id) {
                s.snoozed_until = None;
            }
        });
        self.refresh_dock_badge();
        cx.notify();
        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        let sid = session_id.clone();
        cx.spawn(async move |_e, cx| {
            if let Err(error) = client.sessions.unsnooze(&sid).await {
                let msg = format!("Unable to unsnooze the session: {error}");
                let _ = cx.update(|cx| {
                    if let Some(a) = entity.upgrade() {
                        a.update(cx, |this, cx| {
                            this.update_sessions(|sessions| {
                                if let Some(s) = sessions.iter_mut().find(|s| s.id == sid) {
                                    s.snoozed_until = previous;
                                }
                            });
                            this.refresh_dock_badge();
                            this.set_error_for_session(&sid, msg, cx);
                            cx.notify();
                        });
                    }
                });
            }
        })
        .detach();
    }

    /// The focused chat a session shortcut acts on: the active pane's chat,
    /// falling back to the last session picked in the sidebar. Drafts are
    /// excluded: the sidebar and workspace treat them differently from
    /// saved sessions.
    pub(crate) fn focused_session_id(&self) -> Option<String> {
        let pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".to_string());
        let session_id = self
            .active_session_for_pane(&pane_id)
            .or_else(|| self.selected_session_id.clone())?;
        if self.sidebar_draft_ids.contains(&session_id) {
            return None;
        }
        Some(session_id)
    }

    /// Toggle the pinned mark on the chat the user is looking at.
    pub(crate) fn toggle_pin_selected_session(&mut self, cx: &mut Context<Self>) {
        if let Some(session_id) = self.focused_session_id() {
            self.toggle_pin_session(session_id, cx);
        }
    }

    /// Toggle the settled mark on the chat the user is looking at: the active
    /// pane's chat, falling back to the last session picked in the sidebar.
    /// A settled chat comes back to active; an active one files away.
    pub(crate) fn toggle_settle_selected_session(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.focused_session_id() else {
            return;
        };
        let settled = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .is_some_and(|session| session.settled_at.is_some());
        self.set_settled(session_id, !settled, cx);
    }

    /// Next/previous neighbour of `session_id` in the visible sidebar list,
    /// preferring the same project group. Captured before the chat leaves
    /// so settle and delete can hand the pane to it instead of blanking.
    pub(crate) fn neighbour_session_id(&self, session_id: &str) -> Option<String> {
        let (merged_sessions, merged_projects, _) = self.merged_sidebar_data();
        let project_of = |id: &str| -> Option<String> {
            merged_sessions
                .iter()
                .find(|s| s.id == id)
                .and_then(|session| {
                    merged_projects
                        .iter()
                        .find(|project| project.matches_session(session))
                        .map(|project| project.id.clone())
                })
        };
        let own_project = project_of(session_id);
        let ids = self.visible_session_ids();
        let pos = ids.iter().position(|id| id == session_id)?;
        let same_project = |id: &str| project_of(id) == own_project;
        ids[pos + 1..]
            .iter()
            .find(|id| same_project(id))
            .or_else(|| ids[..pos].iter().rev().find(|id| same_project(id)))
            .or_else(|| ids.get(pos + 1))
            .or_else(|| ids[..pos].iter().rev().next())
            .cloned()
            .filter(|id| id != session_id)
    }

    /// Delete a session. The server removes it first; only then do its tabs,
    /// workspace and cached state go, so a refused delete changes nothing.
    pub(crate) fn delete_session(&mut self, id: String, cx: &mut Context<Self>) {
        let replacement = (self.selected_session_id.as_deref() == Some(id.as_str())
            || self.focused_session_id().as_deref() == Some(id.as_str()))
        .then(|| self.neighbour_session_id(&id))
        .flatten();
        let client = self.client_for_session(&id);
        let del_id = id;
        cx.spawn(async move |entity, cx| {
            if let Err(error) = client.sessions.delete(&del_id).await {
                let message = format!("Unable to delete the session: {error}");
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| this.set_error(message, cx));
                    }
                });
                return;
            }
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.finish_delete_session(del_id, replacement, cx)
                    });
                }
            });
        })
        .detach();
    }

    /// Local teardown for a session the server has already deleted.
    fn finish_delete_session(
        &mut self,
        id: String,
        replacement: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let was_selected = self.selected_session_id.as_deref() == Some(&id);
        // The owning server is read first: once the chat leaves the lists and
        // its hint is dropped below, nothing says which server held it.
        if let Some(env_id) = self.env_id_for_session(&id) {
            self.forget_session_caches(&env_id, &id);
        }
        let closed = self.closed_chat(&id);
        self.edit_all_sessions(|v| v.retain(|s| s.id != id));
        self.refresh_dock_badge();
        // The chat is gone, so its remembered position is too.
        self.forget_transcript_scroll_position(&id, cx);
        self.close_matching_workspace_tabs(|t| t.id() == format!("chat:{id}"), cx);
        for root in self.project_workspace_roots.values_mut() {
            console_ui::workspace::ops::close_matching_tabs(root, |t| {
                t.id() == format!("chat:{id}")
            });
        }
        // Deleting a chat removes its own desk with it (worktree desks too,
        // once their last chat goes).
        self.sweep_dead_workspaces(Some(closed), cx);
        // The sweep may have parked or emptied the desk: open the neighbour
        // that was captured before the delete, unless a sibling tab took it.
        if was_selected
            && let Some(next_id) = replacement
            && self.selected_session_id.as_deref() != Some(next_id.as_str())
            && self
                .selected_session_id
                .as_deref()
                .is_none_or(|selected| selected == id)
            && self.sessions_iter().any(|session| session.id == next_id)
        {
            self.select_and_open_session(next_id, cx);
        }
        // Drop all run-derived state for the deleted session.
        self.running_sessions.remove(&id);
        self.pending_questions.remove(&id);
        self.question_selected.remove(&id);
        self.agent_notices.remove(&id);
        // No sibling tab took the pane and no neighbour was opened above:
        // blank it, as before.
        if was_selected && self.selected_session_id.as_deref() == Some(&id) {
            let next_id = self
                .active_pane_id
                .as_deref()
                .and_then(|pane_id| self.active_session_for_pane(pane_id))
                .filter(|next| next != &id);
            match next_id {
                Some(next_id) => {
                    self.selected_session_id = Some(next_id.clone());
                    self.load_session_messages_for_pane(
                        self.active_pane_id
                            .clone()
                            .unwrap_or_else(|| "pane-main".to_string()),
                        next_id,
                        cx,
                    );
                }
                None => {
                    self.selected_session_id = None;
                    let pane_id = self
                        .active_pane_id
                        .clone()
                        .unwrap_or_else(|| "pane-main".to_string());
                    self.composer_for_pane(&pane_id).update(cx, |input, cx| {
                        input.set_prompt_history(Vec::new(), cx);
                    });
                    self.transcript_for_pane(&pane_id).update(cx, |t, cx| {
                        t.set_turns(Vec::new(), cx);
                    });
                }
            }
        }
        self.refresh_file_tree(cx);
        cx.notify();
    }

    /// Delete the currently focused chat session. If the session is running
    /// an active task/agent, presents a confirmation dialog first to prevent
    /// unintentional interruption; otherwise soft-deletes it immediately.
    pub(crate) fn delete_selected_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.focused_session_id() else {
            return;
        };

        if self.is_session_running(&session_id) {
            let session_title = self
                .sessions_iter()
                .find(|s| s.id == session_id)
                .map(|s| s.title.clone())
                .unwrap_or_else(|| "Untitled".to_string());
            let to_delete = session_id;
            let entity = cx.entity().downgrade();
            crate::window::confirm_then(
                window,
                cx,
                &format!("Delete \"{session_title}\"?"),
                move |_window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.delete_session(to_delete, cx);
                        });
                    }
                },
            );
        } else {
            self.delete_session(session_id, cx);
        }
    }

    fn set_settled(&mut self, session_id: String, settled: bool, cx: &mut Context<Self>) {
        let Some(previous) = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .map(|session| (session.settled_at, session.pinned_at))
        else {
            return;
        };
        // Settling the chat on screen hands the pane to its next neighbour in
        // the same project group (previous when it was last) instead of
        // leaving an empty desk. Captured before the optimistic mark, which
        // is what the visible list excludes.
        let settle_replacement: Option<String> = if settled
            && (self.selected_session_id.as_deref() == Some(session_id.as_str())
                || self.focused_session_id().as_deref() == Some(session_id.as_str()))
        {
            self.neighbour_session_id(&session_id)
        } else {
            None
        };
        self.update_sessions(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) {
                session.settled_at = if settled {
                    Some(chrono::Utc::now().timestamp_millis())
                } else {
                    None
                };
                // Pinned and settled are mutually exclusive: settling unpins.
                if settled {
                    session.pinned_at = None;
                    session.snoozed_until = None;
                }
            }
        });
        // A settled chat drops out of the Dock badge count, an unsettled one
        // comes back into it.
        self.refresh_dock_badge();
        cx.notify();

        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            let outcome = if settled {
                client.sessions.settle(&session_id).await
            } else {
                client.sessions.unsettle(&session_id).await
            };
            match outcome {
                Ok(()) => {
                    if settled {
                        let sid = session_id.clone();
                        let replacement = settle_replacement.clone();
                        let _ = cx.update(|cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, cx| {
                                    this.close_session_chat_tabs(&sid, cx);
                                    // Settling closes the whole workspace, not
                                    // just the chat tab: splits, terminals and
                                    // browsers go with it.
                                    let closed = this.closed_chat(&sid);
                                    this.sweep_dead_workspaces(Some(closed), cx);
                                    // Only when closing left the pane without a
                                    // chat (a sibling tab may already have taken
                                    // it) does the captured neighbour open, so
                                    // settling some other chat never steals focus.
                                    if let Some(next_id) = replacement
                                        && this.selected_session_id.as_deref()
                                            != Some(next_id.as_str())
                                        && this
                                            .selected_session_id
                                            .as_deref()
                                            .is_none_or(|selected| selected == sid)
                                    {
                                        this.select_and_open_session(next_id, cx);
                                    }
                                    cx.notify();
                                });
                            }
                        });
                    }
                }
                Err(error) => {
                    let message = format!("Unable to settle: {error}");
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                // Roll the optimistic mark back before
                                // showing the server's refusal.
                                this.update_sessions(|sessions| {
                                    if let Some(session) =
                                        sessions.iter_mut().find(|session| session.id == session_id)
                                    {
                                        (session.settled_at, session.pinned_at) = previous;
                                    }
                                });
                                this.refresh_dock_badge();
                                this.set_error_for_session(&session_id, message, cx)
                            });
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Fork the pane's session through one assistant message into a new idle
    /// chat sharing cwd/worktree, then open the fork in that pane. Allowed
    /// while the source is running: only finalized messages carry a
    /// server-assigned id, so the in-flight message simply has no fork
    /// button, and the fork sits idle until prompted.
    pub fn fork_session_for_pane(
        &mut self,
        pane_id: String,
        message_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.active_session_for_pane(&pane_id) else {
            return;
        };
        let fork_server = self
            .active_session_for_pane(&pane_id)
            .and_then(|id| self.env_id_for_session(&id));
        let client = self.client_for_pane(&pane_id);
        cx.spawn(async move |entity, cx| {
            match client.sessions.fork(&session_id, &message_id).await {
                Ok(header) => {
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                let new_id = header.id.clone();
                                this.add_session_to_server(
                                    fork_server.as_deref(),
                                    console_core::types::session::session_list_item_from_header(
                                        &header,
                                    ),
                                );
                                this.active_pane_id = Some(pane_id.clone());
                                this.select_and_open_session(new_id, cx);
                            });
                        }
                    });
                }
                Err(error) => {
                    let message = format!("Unable to fork session: {error}");
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.set_error_for_session(&session_id, message, cx)
                            });
                        }
                    });
                }
            }
        })
        .detach();
    }
}
