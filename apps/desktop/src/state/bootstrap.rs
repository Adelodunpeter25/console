//! Startup backend bootstrap & background polling routines.

use gpui::Context;

use super::app::ConsoleDesktopApp;
use super::floating_composer::FLOATING_KEY;

impl ConsoleDesktopApp {
    /// Subscribe to the floating composer's prompt field.
    ///
    /// It is a real `ComposerInput` entity even though the card's state lives on
    /// the app, so it emits the same events as a pane's composer: Enter
    /// submits, a paste stages images, Backspace on an empty field drops the
    /// last attachment.
    pub(crate) fn wire_floating_composer_input(&mut self, cx: &mut Context<Self>) {
        use console_ui::input::{ComposerAttachmentPaste, ComposerEvent, ComposerLargePaste};
        let input = self.floating_composer.input.clone();
        self._subscriptions.push(cx.subscribe(
            &input,
            |this, _input, event: &ComposerEvent, cx| match event {
                ComposerEvent::Edited => {
                    this.stash_floating_prompt(cx);
                    cx.notify();
                }
                ComposerEvent::Submit(prompt, context_files) => {
                    this.submit_floating_composer(prompt.clone(), context_files.clone(), cx);
                }
                ComposerEvent::BackspaceOnEmpty => {
                    let count = this.attachments_for_pane(FLOATING_KEY).len();
                    if count > 0 {
                        this.remove_attachment(FLOATING_KEY, count - 1, cx);
                    }
                    cx.notify();
                }
                _ => cx.notify(),
            },
        ));
        self._subscriptions.push(cx.subscribe(
            &input,
            |this, _input, event: &ComposerAttachmentPaste, cx| {
                this.stage_clipboard_attachments(FLOATING_KEY, event.0.clone(), cx);
                cx.notify();
            },
        ));
        self._subscriptions.push(cx.subscribe(
            &input,
            |this, _input, event: &ComposerLargePaste, cx| {
                this.stage_floating_paste(event.text.clone(), cx);
                cx.notify();
            },
        ));
        self._subscriptions.push(cx.subscribe(
            &input,
            |this, _input, event: &console_ui::input::ComposerImagesRemoved, cx| {
                this.remove_images_by_number(FLOATING_KEY, &event.0, cx);
            },
        ));
        self._subscriptions.push(cx.subscribe(
            &input,
            |this, _input, event: &console_ui::input::ComposerImagePreview, cx| {
                this.preview_attachment(FLOATING_KEY, event.0 - 1, cx);
            },
        ));
    }

    pub(crate) fn wire_palette_callbacks(&mut self, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        self.quick_open_palette.update(cx, |palette, cx| {
            palette.set_on_open_file(
                move |path, _window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            // One routing rule for every open: beside the
                            // chat when one is pinned, the active pane
                            // otherwise.
                            this.open_file_tab(path, cx);
                        });
                    }
                },
                cx,
            );
        });

        let entity = cx.entity().downgrade();
        self.project_browse_palette.update(cx, |palette, cx| {
            palette.set_on_select_project(
                move |path, _window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| this.add_project_from_path(path, cx));
                    }
                },
                cx,
            );
        });

        let entity = cx.entity().downgrade();
        self.global_search_panel.update(cx, |panel, cx| {
            panel.set_on_open_match(
                move |rel_path, line_number, window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            let source_pane = this
                                .active_pane_id
                                .clone()
                                .unwrap_or_else(|| "pane-main".to_string());
                            let Some(root) = this.pane_folder(&source_pane) else {
                                return;
                            };
                            let absolute = console_ui::utils::join_path_lexical(&root, rel_path);
                            let target_pane = this.target_subtab_pane_id();
                            this.open_file_tab_at_line(
                                &target_pane,
                                absolute,
                                line_number,
                                Some(window),
                                cx,
                            );
                        });
                    }
                },
                cx,
            );
        });
    }

    pub(crate) fn bootstrap_backend(
        &mut self,
        target: crate::window::WindowLaunchTarget,
        cx: &mut Context<Self>,
    ) {
        match &target {
            crate::window::WindowLaunchTarget::RestorePersisted => {
                let pane_ids: Vec<String> = self
                    .workspace_root
                    .leaves()
                    .into_iter()
                    .filter(|leaf| self.active_session_for_pane(&leaf.id).is_some())
                    .map(|leaf| leaf.id.clone())
                    .collect();
                for pane_id in pane_ids {
                    self.ensure_transcript_for_pane(&pane_id, cx)
                        .update(cx, |t, cx| {
                            t.set_loading(true, cx);
                        });
                }
            }
            crate::window::WindowLaunchTarget::Session(_) => {
                let pane_id = self
                    .active_pane_id
                    .clone()
                    .unwrap_or_else(|| "pane-main".to_string());
                self.ensure_transcript_for_pane(&pane_id, cx)
                    .update(cx, |t, cx| {
                        t.set_loading(true, cx);
                    });
            }
            crate::window::WindowLaunchTarget::Fresh { .. } => {}
        }
        // Restore every desk's chat now, before any server has answered. Each
        // load resolves its chat's own server from the saved owners, so a chat
        // on a server that has not listed anything yet is waited for rather
        // than fetched from the wrong one.
        if matches!(target, crate::window::WindowLaunchTarget::RestorePersisted) {
            let mut to_load = Vec::new();
            let mut empty_panes = Vec::new();
            for leaf in self.workspace_root.leaves() {
                match self.active_session_for_pane(&leaf.id) {
                    Some(session_id) => to_load.push((leaf.id.clone(), session_id)),
                    None => empty_panes.push(leaf.id.clone()),
                }
            }
            for pane_id in empty_panes {
                self.ensure_transcript_for_pane(&pane_id, cx)
                    .update(cx, |t, cx| {
                        t.set_loading(false, cx);
                    });
                self.restore_draft_for_pane(&pane_id, None, cx);
            }
            for (pane_id, session_id) in to_load {
                if self.active_pane_id.as_deref() == Some(&pane_id)
                    || self.selected_session_id.is_none()
                {
                    self.selected_session_id = Some(session_id.clone());
                }
                self.restore_draft_for_pane(&pane_id, Some(&session_id), cx);
                self.load_session_messages_for_pane(pane_id, session_id, cx);
            }
        }
        if let crate::window::WindowLaunchTarget::Session(session_id) = target {
            // Its title and project come from the list on its way.
            self.open_when_listed = Some(session_id);
        }
        // The server the first screen reads from: the starting rule's pick. The
        // rest load their models as their event streams connect.
        self.boot_server_id = self.starting_server_id();
        if let Some(server_id) = self.boot_server_id.clone() {
            self.ensure_catalog(&server_id, cx);
        }

        // A safety net only: the event stream delivers changes as they happen
        // and refetches the lists itself when it had to reset. A server whose
        // stream stayed up since the last refetch is skipped; every server is
        // still refetched now and then in case an event was lost anyway.
        cx.spawn(async move |entity, cx| {
            const SAMPLE: std::time::Duration = std::time::Duration::from_secs(30);
            const REFETCH_EVERY: u32 = 10;
            const FULL_EVERY: u32 = 60;
            let mut unsteady = std::collections::HashSet::<String>::new();
            let mut tick = 0u32;
            let mut since_full = 0u32;
            loop {
                cx.background_executor().timer(SAMPLE).await;
                tick += 1;
                since_full += 1;
                let _ = cx.update(|cx| {
                    let Some(app) = entity.upgrade() else { return };
                    app.update(cx, |this, cx| {
                        let connections = console_core::connections::shared();
                        for env in &this.environments {
                            if connections.status(&env.id) != console_core::ServerStatus::Online
                                || !this.bus_streams.contains_key(&env.id)
                            {
                                unsteady.insert(env.id.clone());
                            }
                        }
                        if tick % REFETCH_EVERY != 0 || !this.is_window_active {
                            return;
                        }
                        let due: Vec<String> = if since_full >= FULL_EVERY {
                            since_full = 0;
                            this.environments.iter().map(|e| e.id.clone()).collect()
                        } else {
                            this.environments
                                .iter()
                                .filter(|e| unsteady.contains(&e.id))
                                .map(|e| e.id.clone())
                                .collect()
                        };
                        unsteady.clear();
                        if due.is_empty() {
                            return;
                        }
                        for env_id in due {
                            this.load_environment_sessions(env_id, cx);
                        }
                        this.refresh_draft_session_ids(cx);
                    });
                });
            }
        })
        .detach();
    }

    /// The first screen's server has listed its chats and projects: settle
    /// which project the desk belongs to.
    pub(crate) fn adopt_boot_project(&mut self, cx: &mut Context<Self>) {
        if self.selected_project_id.is_none() {
            // The workspace key, so a restored worktree chat lands in its
            // worktree's workspace.
            self.selected_project_id = self
                .selected_session_id
                .as_deref()
                .and_then(|sid| self.sessions_iter().find(|s| s.id == sid))
                .and_then(|session| self.workspace_key_for_header(session));
        }
        let active_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".into());
        let mut needs_branches = false;
        if let Some(state) = self.workspace_pane_states.get_mut(&active_id) {
            if state.selected_project_id.is_none() {
                state.selected_project_id = self.selected_project_id.clone();
            }
            needs_branches = state.branch_cwd.is_none();
        }
        if needs_branches && let Some(project) = self.selected_project_for_pane(&active_id) {
            self.reload_branches_for_pane(active_id, project.path, cx);
        }
        cx.notify();
    }
}
