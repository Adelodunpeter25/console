use console_core::types::git::GitBranchInfo;
use console_core::{
    ApprovalMode, SelectedModel, ThinkingLevel, UpdateSessionDto, WorkspaceTabConfig,
};
use console_ui::chat::TranscriptView;
use console_ui::input::{
    ComposerAttachmentPaste, ComposerEvent, ComposerInput, ComposerLargePaste,
};
use console_ui::model_picker::PickerTab;
use console_ui::primitives::menu::ContextMenuHandle;
use console_ui::workspace::ops as workspace_ops;
use gpui::{App, AppContext, Context, Entity, FocusHandle, Focusable as _, Window};
use std::rc::Rc;

use crate::state::app::ConsoleDesktopApp;
use crate::types::WorkspacePaneState;

impl ConsoleDesktopApp {
    pub(crate) fn ensure_workspace_pane_state(
        &mut self,
        pane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_pane_states.contains_key(pane_id) {
            return;
        }

        let transcript_view = self.ensure_transcript_for_pane(pane_id, cx);
        self.pending_transcripts.remove(pane_id);
        let composer_input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .enable_large_paste_chip()
                .allow_empty_submit(true)
        });
        let question_input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Type your answer...")
        });
        let model_search = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Search models...")
        });
        let entity = cx.entity().downgrade();
        let pane_id_owned = pane_id.to_string();
        let model_menu = ContextMenuHandle::new(cx).on_toggle({
            let entity = entity.clone();
            let search = model_search.clone();
            let pane_id_owned = pane_id_owned;
            move |open, window, cx| {
                if open {
                    if let Some(app) = entity.upgrade() {
                        let pane_id = pane_id_owned.clone();
                        cx.defer(move |cx| {
                            if let Some(window) = cx.active_window() {
                                let _ = window.update(cx, |_, _window, cx| {
                                    app.update(cx, |this, cx| {
                                        this.ensure_catalog_for_pane(&pane_id, cx);
                                    });
                                });
                            }
                        });
                    }
                    search.update(cx, |input, cx| input.clear(cx));
                    let focus = search.read(cx).focus();
                    let weak = entity.clone();
                    let pane_id_owned = pane_id_owned.clone();
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |window, cx| {
                            let still_open = weak.upgrade().is_some_and(|app| {
                                app.read(cx).pane_model_menu(&pane_id_owned).is_open()
                            });
                            if still_open {
                                window.focus(&focus, cx);
                            }
                        });
                    });
                }
            }
        });
        // Opening the project menu fetches the GitHub repo list if it was
        // never loaded for this server, so a token connected elsewhere (or
        // after boot) still shows the repos without a restart.
        let project_menu = {
            let entity = entity.clone();
            ContextMenuHandle::new(cx).on_toggle(move |open, _window, cx| {
                if open && let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| this.ensure_github_repos(cx));
                }
            })
        };
        let branch_pane_id = pane_id.to_string();
        let branch_menu = ContextMenuHandle::new(cx).on_toggle({
            let entity = entity.clone();
            move |open, _window, cx| {
                if open && let Some(app) = entity.upgrade() {
                    let pane_id = branch_pane_id.clone();
                    app.update(cx, |this, cx| {
                        let session_cwd = this
                            .active_session_for_pane(&pane_id)
                            .and_then(|sid| this.sessions_iter().find(|s| s.id == sid))
                            .map(|s| s.cwd.clone())
                            .filter(|cwd| !cwd.is_empty());
                        let target_cwd = session_cwd.or_else(|| {
                            this.selected_project_for_pane(&pane_id)
                                .map(|project| project.path)
                        });
                        if let Some(cwd) = target_cwd {
                            this.reload_branches_for_pane(pane_id, cwd, cx);
                        }
                    });
                }
            }
        });
        let thinking_menu = ContextMenuHandle::new(cx);
        let subagents_menu = ContextMenuHandle::new(cx);
        let shells_menu = ContextMenuHandle::new(cx);
        let automations_menu = ContextMenuHandle::new(cx);
        let usage_pane_id = pane_id.to_string();
        let usage_menu = ContextMenuHandle::new(cx).on_toggle({
            let entity = entity;
            move |open, _window, cx| {
                if open && let Some(app) = entity.upgrade() {
                    let pane_id = usage_pane_id.clone();
                    app.update(cx, |this, cx| {
                        let session_id = this.active_session_for_pane(&pane_id).unwrap_or_default();
                        this.maybe_fetch_usage(&session_id, cx);
                        this.fetch_context_usage(&session_id, cx);
                    });
                }
            }
        });

        let submit_pane_id = pane_id.to_string();
        let edit_pane_id = pane_id.to_string();
        let steer_pane_id = pane_id.to_string();
        self._subscriptions.push(cx.subscribe(
            &composer_input,
            move |this, input, event: &ComposerEvent, cx| match event {
                ComposerEvent::Submit(prompt, context_files) => {
                    let context_files = context_files.clone();
                    let prompt = this.prompt_with_staged_comments(&submit_pane_id, prompt, cx);
                    if prompt.trim().is_empty() {
                        return;
                    }
                    this.reveal_chat_for_pane(&submit_pane_id, cx);
                    if this.is_active_session_running_for_pane(&submit_pane_id) {
                        let attachments = this.attachments_for_pane(&submit_pane_id).to_vec();
                        let annotations = this.annotations_for_pane(&submit_pane_id).to_vec();
                        this.queue_prompt_for_pane(
                            submit_pane_id.clone(),
                            prompt,
                            attachments,
                            annotations,
                            context_files,
                            cx,
                        );
                        return;
                    }
                    this.active_pane_id = Some(submit_pane_id.clone());
                    this.selected_session_id = this.active_session_for_pane(&submit_pane_id);
                    let attachments = this.attachments_for_pane(&submit_pane_id).to_vec();
                    let annotations = this.annotations_for_pane(&submit_pane_id).to_vec();
                    this.submit_prompt_with_context(
                        prompt,
                        attachments,
                        annotations,
                        context_files,
                        cx,
                    );
                }
                ComposerEvent::SubmitSteer(prompt, context_files) => {
                    let prompt = this.prompt_with_staged_comments(&steer_pane_id, prompt, cx);
                    this.submit_steer_for_pane(
                        steer_pane_id.clone(),
                        prompt,
                        context_files.clone(),
                        cx,
                    );
                }
                ComposerEvent::Edited => {
                    // Save raw text for crash safety; only clears an emptied draft from sidebar_draft_ids.
                    let input = input.read(cx);
                    let text = input.content().to_string();
                    let mentions = input.mentions().to_vec();
                    let session_id = this.active_session_for_pane(&edit_pane_id);
                    let attachments = this.attachments_for_pane(&edit_pane_id);
                    let annotations = this.annotations_for_pane(&edit_pane_id);
                    let changed = this.save_draft_for_session_with_context(
                        session_id.as_deref(),
                        &text,
                        &mentions,
                        &[],
                        &attachments,
                        &annotations,
                        cx,
                    );
                    if let Some(session_id) = session_id {
                        if text.trim().is_empty()
                            && attachments.is_empty()
                            && annotations.is_empty()
                        {
                            this.sidebar_draft_ids.remove(&session_id);
                        }
                        if changed {
                            this.schedule_draft_push(session_id, cx);
                        }
                    }
                }
                ComposerEvent::HistoryRecalled {
                    message_id,
                    is_draft,
                } => {
                    this.restore_recalled_attachments(
                        &edit_pane_id,
                        message_id.as_deref(),
                        *is_draft,
                        cx,
                    );
                }
                ComposerEvent::Focus => {
                    this.transcript_for_pane(&edit_pane_id)
                        .update(cx, |transcript, cx| transcript.drop_selection(cx));
                }
                _ => {}
            },
        ));
        self._subscriptions.push(cx.subscribe(
            &model_search,
            |_this, _input, event: &ComposerEvent, cx| match event {
                ComposerEvent::Edited | ComposerEvent::Focus => cx.notify(),
                _ => {}
            },
        ));
        let question_pane_id = pane_id.to_string();
        let paste_pane_id = pane_id.to_string();
        self._subscriptions.push(cx.subscribe(
            &composer_input,
            move |this, _input, event: &ComposerAttachmentPaste, cx| {
                this.stage_clipboard_attachments(&paste_pane_id, event.0.clone(), cx);
            },
        ));
        let removed_pane_id = pane_id.to_string();
        self._subscriptions.push(cx.subscribe(
            &composer_input,
            move |this, _input, event: &console_ui::input::ComposerImagesRemoved, cx| {
                this.remove_images_by_number(&removed_pane_id, &event.0, cx);
            },
        ));
        let preview_pane_id = pane_id.to_string();
        self._subscriptions.push(cx.subscribe(
            &composer_input,
            move |this, _input, event: &console_ui::input::ComposerImagePreview, cx| {
                this.preview_attachment(&preview_pane_id, event.0 - 1, cx);
            },
        ));
        let large_paste_pane_id = pane_id.to_string();
        self._subscriptions.push(cx.subscribe(
            &composer_input,
            move |this, _input, event: &ComposerLargePaste, cx| {
                this.stage_large_paste(&large_paste_pane_id, event.text.clone(), cx);
            },
        ));
        self._subscriptions.push(cx.subscribe(
            &question_input,
            move |this, _input, event: &ComposerEvent, cx| match event {
                // Typing is repainted by the input entity itself.
                ComposerEvent::Edited => {}
                ComposerEvent::Focus => cx.notify(),
                ComposerEvent::Submit(answer, _) if !answer.trim().is_empty() => {
                    if let Some(session_id) = this.active_session_for_pane(&question_pane_id) {
                        this.answer_pending_question_for_session(
                            session_id,
                            serde_json::Value::String(answer.trim().to_owned()),
                            cx,
                        );
                    }
                }
                _ => {}
            },
        ));
        self.workspace_pane_states.insert(
            pane_id.to_string(),
            WorkspacePaneState {
                transcript_view,
                composer_input,
                question_input,
                selected_model: self.selected_model.clone(),
                active_picker_tab: self.active_picker_tab.clone(),
                approval_mode: self.approval_mode,
                thinking_level: self.thinking_level,
                model_menu,
                thinking_menu,
                usage_menu,
                subagents_menu,
                shells_menu,
                automations_menu,
                selected_project_id: self.selected_project_id.clone(),
                branches: self.branches.clone(),
                branch_loaded: self.branch_loaded,
                branch_is_git_repository: self.branch_is_git_repository,
                branch_cwd: None,
                branch_request_seq: 0,
                branch_pending: self.branch_pending,
                project_menu,
                branch_menu,
                model_search,
                loaded_session_id: None,
                comments_project: None,
                file_comments: Vec::new(),
                pending_staged_comments: Vec::new(),
                next_file_comment_id: 1,
                tab_strip_follow: console_ui::workspace::TabStripFollow::new(),
            },
        );
        let active_session = self.active_session_for_pane(pane_id);
        self.restore_draft_for_pane(pane_id, active_session.as_deref(), cx);
    }

    pub(crate) fn ensure_transcript_for_pane(
        &mut self,
        pane_id: &str,
        cx: &mut Context<Self>,
    ) -> Entity<TranscriptView> {
        if pane_id == "pane-main" {
            return self.transcript_view.clone();
        }
        if let Some(state) = self.workspace_pane_states.get(pane_id) {
            return state.transcript_view.clone();
        }
        if let Some(transcript) = self.pending_transcripts.get(pane_id) {
            return transcript.clone();
        }
        let entity = cx.entity().downgrade();
        let pane_id_owned = pane_id.to_string();
        let fs = self.client_for_pane(pane_id).fs;
        let transcript_view = cx.new(TranscriptView::new);
        transcript_view.update(cx, |transcript, _cx| {
            super::super::transcript_wiring::wire_preview_image(transcript, entity.clone());
            super::super::transcript_wiring::wire_open_file_for_pane(
                transcript,
                entity.clone(),
                pane_id_owned.clone(),
                fs,
            );
            super::super::transcript_wiring::wire_open_change_for_pane(
                transcript,
                entity.clone(),
                pane_id_owned.clone(),
            );
            super::super::transcript_wiring::wire_tool_result_for_pane(
                transcript,
                entity.clone(),
                pane_id_owned.clone(),
            );
            super::super::transcript_wiring::wire_fork_for_pane(
                transcript,
                entity.clone(),
                pane_id_owned.clone(),
            );
            super::super::transcript_wiring::wire_cite_for_pane(
                transcript,
                entity.clone(),
                pane_id_owned.clone(),
            );
        });
        self.pending_transcripts
            .insert(pane_id_owned, transcript_view.clone());
        transcript_view
    }

    pub(crate) fn transcript_for_pane(&self, pane_id: &str) -> Entity<TranscriptView> {
        if pane_id == "pane-main" {
            self.transcript_view.clone()
        } else {
            self.workspace_pane_states
                .get(pane_id)
                .map(|state| state.transcript_view.clone())
                .or_else(|| self.pending_transcripts.get(pane_id).cloned())
                .unwrap_or_else(|| self.transcript_view.clone())
        }
    }

    /// The transcript of a pane that exists, or `None`.
    ///
    /// [`Self::transcript_for_pane`] falls back to the main transcript, which
    /// is right for rendering but wrong for a scroll snapshot: it would
    /// record the main pane's position under a pane that has none.
    pub(crate) fn transcript_for_pane_checked(
        &self,
        pane_id: &str,
    ) -> Option<Entity<TranscriptView>> {
        if pane_id == "pane-main" {
            return Some(self.transcript_view.clone());
        }
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.transcript_view.clone())
            .or_else(|| self.pending_transcripts.get(pane_id).cloned())
    }

    pub(crate) fn composer_for_pane(&self, pane_id: &str) -> Entity<ComposerInput> {
        if pane_id == "pane-main" {
            self.composer_input.clone()
        } else {
            self.workspace_pane_states
                .get(pane_id)
                .map(|state| state.composer_input.clone())
                .unwrap_or_else(|| self.composer_input.clone())
        }
    }

    /// The composer's text-input focus handle: the pane's, or the floating
    /// card's for its reserved key.
    pub(crate) fn composer_focus_handle(&self, pane_id: &str, cx: &App) -> FocusHandle {
        if pane_id == crate::state::floating_composer::FLOATING_KEY {
            self.floating_composer.input.read(cx).focus()
        } else {
            self.composer_for_pane(pane_id).read(cx).focus()
        }
    }

    /// Put keyboard focus back on a composer's text input: the pane's, or the
    /// floating card's for its reserved key. Drop targets and pickers call
    /// this after their interaction so typing continues immediately.
    pub(crate) fn focus_composer_for(&self, pane_id: &str, window: &mut Window, cx: &mut App) {
        let handle = self.composer_focus_handle(pane_id, cx);
        window.focus(&handle, cx);
    }

    pub(crate) fn question_input_for_pane(&self, pane_id: &str) -> Entity<ComposerInput> {
        if pane_id == "pane-main" {
            self.question_input.clone()
        } else {
            self.workspace_pane_states
                .get(pane_id)
                .map(|state| state.question_input.clone())
                .unwrap_or_else(|| self.question_input.clone())
        }
    }

    /// Clear the answer fields of every pane currently showing `session_id`.
    /// Scoped so clearing one chat's answered question never wipes text being
    /// typed into another chat's question card.
    pub(crate) fn clear_question_inputs_for_session(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        let tab_id = format!("chat:{session_id}");
        let pane_ids: Vec<String> = self
            .workspace_root
            .leaves()
            .iter()
            .filter(|leaf| leaf.active_tab_id.as_deref() == Some(tab_id.as_str()))
            .map(|leaf| leaf.id.clone())
            .collect();
        for pane_id in &pane_ids {
            self.question_input_for_pane(pane_id)
                .update(cx, |input, cx| input.clear(cx));
        }
    }

    pub(crate) fn active_transcript_view(&self) -> Entity<TranscriptView> {
        self.active_pane_id
            .as_deref()
            .map(|pane_id| self.transcript_for_pane(pane_id))
            .unwrap_or_else(|| self.transcript_view.clone())
    }

    pub(crate) fn active_composer_input(&self) -> Entity<ComposerInput> {
        self.active_pane_id
            .as_deref()
            .map(|pane_id| self.composer_for_pane(pane_id))
            .unwrap_or_else(|| self.composer_input.clone())
    }

    /// Insert a Cite quote (markdown `>` block with a trailing blank line)
    /// into the pane's composer at the caret and focus it, ready for the
    /// user's comment below the quote.
    pub(crate) fn cite_quote_into_composer(
        &mut self,
        pane_id: &str,
        quote: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = self.composer_for_pane(pane_id);
        composer.update(cx, |input, cx| {
            let content = input.content().to_string();
            // The caret must sit on a char boundary or `replace_range` would
            // silently no-op; clamp defensively rather than lose the quote.
            let mut caret = input.cursor().min(content.len());
            while caret > 0 && !content.is_char_boundary(caret) {
                caret -= 1;
            }
            // Start the quote on its own line when the composer already has
            // text before the caret.
            let prefix = if content[..caret]
                .chars()
                .next_back()
                .is_some_and(|c| c != '\n')
            {
                "\n"
            } else {
                ""
            };
            input.replace_range(caret..caret, &format!("{prefix}{quote}"), cx);
            window.focus(&input.focus_handle(cx), cx);
        });
    }

    pub(crate) fn pane_selected_model(&self, pane_id: &str) -> Option<SelectedModel> {
        self.workspace_pane_states
            .get(pane_id)
            .and_then(|state| state.selected_model.clone())
    }

    /// The model the composer picker shows for a pane: the chat's own
    /// model. Run payloads use the same value.
    pub(crate) fn effective_model_for_pane(&self, pane_id: &str) -> Option<SelectedModel> {
        self.pane_selected_model(pane_id)
    }

    pub(crate) fn pane_picker_tab(&self, pane_id: &str) -> PickerTab {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.active_picker_tab.clone())
            .unwrap_or_else(|| self.active_picker_tab.clone())
    }

    pub(crate) fn pane_approval_mode(&self, pane_id: &str) -> ApprovalMode {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.approval_mode)
            .unwrap_or(self.approval_mode)
    }

    pub(crate) fn pane_workspace_key(&self, pane_id: &str) -> Option<String> {
        self.workspace_pane_states
            .get(pane_id)
            .and_then(|state| state.selected_project_id.clone())
            .or_else(|| self.selected_project_id.clone())
    }

    pub(crate) fn pane_branches(&self, pane_id: &str) -> Rc<[GitBranchInfo]> {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.branches.clone())
            .unwrap_or_else(|| self.branches.clone())
    }

    pub(crate) fn pane_branch_loaded(&self, pane_id: &str) -> bool {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.branch_loaded)
            .unwrap_or(self.branch_loaded)
    }

    pub(crate) fn pane_is_git_repository(&self, pane_id: &str) -> bool {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.branch_is_git_repository)
            .unwrap_or(self.branch_is_git_repository)
    }

    pub(crate) fn pane_branch_pending(&self, pane_id: &str) -> bool {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.branch_pending)
            .unwrap_or(self.branch_pending)
    }

    pub(crate) fn pane_model_menu(&self, pane_id: &str) -> ContextMenuHandle {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.model_menu.clone())
            .unwrap_or_else(|| self.model_menu.clone())
    }

    pub(crate) fn pane_thinking_menu(&self, pane_id: &str) -> ContextMenuHandle {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.thinking_menu.clone())
            .unwrap_or_else(|| self.thinking_menu.clone())
    }

    /// The model picker search field for a pane. Always present: the main pane
    /// and every additional pane each own a `ComposerInput` entity so the query
    /// and focus survive the dropdown's per-frame rebuild.
    pub(crate) fn pane_model_search(&self, pane_id: &str) -> Entity<ComposerInput> {
        self.workspace_pane_states
            .get(pane_id)
            .or_else(|| self.workspace_pane_states.get("pane-main"))
            .or_else(|| self.workspace_pane_states.values().next())
            .map(|state| state.model_search.clone())
            .expect("model search field is always present in workspace pane states")
    }

    pub(crate) fn pane_project_menu(&self, pane_id: &str) -> ContextMenuHandle {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.project_menu.clone())
            .unwrap_or_else(|| self.project_menu.clone())
    }

    pub(crate) fn pane_branch_menu(&self, pane_id: &str) -> ContextMenuHandle {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.branch_menu.clone())
            .unwrap_or_else(|| self.branch_menu.clone())
    }

    pub(crate) fn pane_usage_menu(&self, pane_id: &str) -> ContextMenuHandle {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.usage_menu.clone())
            .unwrap_or_else(|| self.usage_menu.clone())
    }

    /// The menu anchoring this pane's subagents popover to its pill.
    pub(crate) fn pane_subagents_menu(&self, pane_id: &str) -> ContextMenuHandle {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.subagents_menu.clone())
            .unwrap_or_else(|| self.subagents_menu.clone())
    }

    /// The menu anchoring this pane's shells popover to its pill.
    pub(crate) fn pane_shells_menu(&self, pane_id: &str) -> ContextMenuHandle {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.shells_menu.clone())
            .unwrap_or_else(|| self.shells_menu.clone())
    }

    /// The menu anchoring this pane's automations & webhooks popover to its pill.
    pub(crate) fn pane_automations_menu(&self, pane_id: &str) -> ContextMenuHandle {
        self.workspace_pane_states
            .get(pane_id)
            .map(|state| state.automations_menu.clone())
            .unwrap_or_else(|| self.automations_menu.clone())
    }

    pub(crate) fn set_pane_model(&mut self, pane_id: &str, model: Option<SelectedModel>) {
        if let Some(state) = self.workspace_pane_states.get_mut(pane_id) {
            state.selected_model = model;
        }
    }

    pub(crate) fn set_pane_picker_tab(&mut self, pane_id: &str, tab: PickerTab) {
        if let Some(state) = self.workspace_pane_states.get_mut(pane_id) {
            state.active_picker_tab = tab;
        }
    }

    pub(crate) fn pane_thinking_level(&self, pane_id: &str) -> Option<ThinkingLevel> {
        let explicit = self
            .workspace_pane_states
            .get(pane_id)
            .and_then(|state| state.thinking_level)
            .or(self.thinking_level);

        if explicit.is_some() {
            return explicit;
        }

        let supported = self.supported_thinking_levels_for_pane(pane_id);
        if supported.is_empty() {
            None
        } else if supported.contains(&ThinkingLevel::Low) {
            Some(ThinkingLevel::Low)
        } else {
            supported.first().copied()
        }
    }

    pub(crate) fn set_pane_thinking_level(&mut self, pane_id: &str, level: Option<ThinkingLevel>) {
        if let Some(state) = self.workspace_pane_states.get_mut(pane_id) {
            state.thinking_level = level;
        } else {
            self.thinking_level = level;
        }
    }

    pub(crate) fn supported_thinking_levels_for_pane(&self, pane_id: &str) -> Vec<ThinkingLevel> {
        self.supported_thinking_levels_for_model(
            self.catalog_server_for_pane(pane_id).as_deref(),
            self.pane_selected_model(pane_id).as_ref(),
        )
    }

    /// Thinking levels a given model of a server supports. Shared with the floating
    /// composer, which has no pane to key off.
    pub(crate) fn supported_thinking_levels_for_model(
        &self,
        server_id: Option<&str>,
        selected: Option<&console_core::SelectedModel>,
    ) -> Vec<ThinkingLevel> {
        let Some(selected) = selected else {
            return Vec::new();
        };

        let catalog = self.catalog(server_id);
        // Check live fetched models first. Levels cross as plain strings;
        // unknown values are skipped (console_core::model_thinking_levels).
        if let Some(models) = catalog.models.get(&selected.provider)
            && let Some(m) = models.iter().find(|m| m.id == selected.model_id)
        {
            let levels = console_core::model_thinking_levels(m);
            if !levels.is_empty() {
                return levels;
            }
        }

        if let Some(entry) = catalog
            .providers
            .iter()
            .find(|p| p.name == selected.provider)
            && let Some(m) = entry.models.iter().find(|m| m.id == selected.model_id)
        {
            let levels = console_core::model_thinking_levels(m);
            if !levels.is_empty() {
                return levels;
            }
        }

        match selected.provider.to_ascii_lowercase().as_str() {
            "claude" => vec![
                ThinkingLevel::Low,
                ThinkingLevel::Medium,
                ThinkingLevel::High,
                ThinkingLevel::XHigh,
                ThinkingLevel::Max,
            ],
            "codex" | "openai" => vec![
                ThinkingLevel::None,
                ThinkingLevel::Minimal,
                ThinkingLevel::Low,
                ThinkingLevel::Medium,
                ThinkingLevel::High,
                ThinkingLevel::XHigh,
                ThinkingLevel::Max,
            ],
            "antigravity" | "google" => vec![
                ThinkingLevel::Minimal,
                ThinkingLevel::Low,
                ThinkingLevel::Medium,
                ThinkingLevel::High,
            ],
            _ => vec![
                ThinkingLevel::Low,
                ThinkingLevel::Medium,
                ThinkingLevel::High,
            ],
        }
    }

    /// Set a specific thinking level for the pane's active model.
    pub fn choose_thinking_level_for_pane(
        &mut self,
        pane_id: &str,
        level: ThinkingLevel,
        cx: &mut Context<Self>,
    ) {
        self.set_pane_thinking_level(pane_id, Some(level));

        self.update_session_settings_for_pane(
            pane_id.to_string(),
            console_core::UpdateSessionDto {
                title: None,
                cwd: None,
                project_id: None,
                model_id: None,
                provider: None,
                approval_mode: None,
                thinking_level: Some(level),
                pinned: None,
            },
            cx,
        );

        cx.notify();
    }

    pub(crate) fn set_pane_approval_mode(&mut self, pane_id: &str, mode: ApprovalMode) {
        if let Some(state) = self.workspace_pane_states.get_mut(pane_id) {
            state.approval_mode = mode;
        } else {
            self.approval_mode = mode;
        }
    }

    /// Shift+Tab from the composer: flip between Plan and Full Access. While
    /// the floating composer is open it flips that card's mode instead — the
    /// session it creates is the one the keypress is about.
    pub fn cycle_approval_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.floating_composer.open {
            self.floating_composer.approval_mode = self.floating_composer.approval_mode.toggled();
            self.stash_floating_prompt(cx);
            cx.notify();
            return;
        }
        let pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".to_string());
        let next = self.pane_approval_mode(&pane_id).toggled();
        self.set_pane_approval_mode(&pane_id, next);
        self.update_session_settings_for_pane(
            pane_id,
            UpdateSessionDto {
                title: None,
                cwd: None,
                project_id: None,
                model_id: None,
                provider: None,
                approval_mode: Some(next.value().to_string()),
                thinking_level: None,
                pinned: None,
            },
            cx,
        );
        // Keep focus in the composer; the stripes re-render with the new mode.
        let composer = self.active_composer_input();
        composer.update(cx, |input, cx| {
            window.focus(&input.focus_handle(cx), cx);
        });
        cx.notify();
    }

    /// Whether the active session for a pane has any messages — used to lock
    /// the project/cwd selector once a chat has started, since each run reloads
    /// `header.cwd` for prompt-ref expansion and all tool paths.
    pub(crate) fn session_has_messages(&self, pane_id: &str) -> bool {
        let Some(session_id) = self.active_session_for_pane(pane_id) else {
            return false;
        };
        // Slim rows carry no message count. A chat that has run has an
        // updated_at later than its creation; the backend guard in
        // session.service.ts is the real safety net for the project lock.
        self.sessions_iter()
            .find(|s| s.id == session_id)
            .is_some_and(|s| s.updated_at > s.created_at)
    }

    /// The pane whose transcript is on screen for the selected chat. The
    /// active pane can be a file or terminal tab, and after desk namespacing
    /// its id no longer matches the chat leaf, so a cite must target the pane
    /// that actually owns the visible composer.
    pub(crate) fn visible_chat_pane_id(&self) -> Option<String> {
        let session_id = self.selected_session_id.as_deref()?;
        self.workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| {
                leaf.active_tab_id.as_deref() == Some(format!("chat:{session_id}").as_str())
                    || leaf.tabs.iter().any(|tab| {
                        matches!(
                            tab,
                            console_core::WorkspaceTabConfig::Chat { session_id: id, .. }
                                if id == session_id
                        )
                    })
            })
            .map(|leaf| leaf.id.clone())
    }

    pub(crate) fn active_session_for_pane(&self, pane_id: &str) -> Option<String> {
        let leaf = self
            .workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| leaf.id == pane_id)?;
        if let Some(session_id) = leaf
            .active_tab_id
            .as_deref()
            .and_then(|tab_id| tab_id.strip_prefix("chat:"))
        {
            return Some(session_id.to_owned());
        }
        // A file/diff/terminal tab is in front, but the pane still belongs to
        // its chats: the file composer must send to the one used most
        // recently instead of creating a new chat on every send.
        leaf.tabs
            .iter()
            .filter_map(|tab| match tab {
                console_core::WorkspaceTabConfig::Chat {
                    session_id,
                    last_active_at_ms,
                    ..
                } => Some((last_active_at_ms.unwrap_or(0), session_id)),
                _ => None,
            })
            .max_by_key(|(last_active, _)| *last_active)
            .map(|(_, session_id)| session_id.clone())
    }

    /// The active leaf's tab id, for places that still want the flat view.
    pub fn active_tab_id(&self) -> Option<String> {
        let pane_id = self.active_pane_id.as_deref()?;
        self.workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| leaf.id == pane_id)
            .and_then(|leaf| leaf.active_tab_id.clone())
    }

    /// Open (or activate) a chat tab for a session in the active pane.
    /// If the chat is already open in any split, focuses that split instead of creating a duplicate.
    pub fn open_chat_tab(
        &mut self,
        session_id: impl Into<String>,
        title: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> String {
        let session_id = session_id.into();
        let tab_id = format!("chat:{session_id}");

        // If this chat is already open in ANY pane in the workspace tree,
        // switch to that pane and select its tab instead of duplicating it into another split.
        if let Some(existing_pane_id) = self.workspace_root.leaves().iter().find_map(|leaf| {
            if leaf.tabs.iter().any(|t| t.id() == tab_id) {
                Some(leaf.id.clone())
            } else {
                None
            }
        }) {
            if self
                .zoomed_pane_id()
                .is_some_and(|zoomed| zoomed != existing_pane_id)
            {
                self.unzoom_workspace();
            }
            workspace_ops::select_tab(&mut self.workspace_root, &existing_pane_id, &tab_id);
            self.active_pane_id = Some(existing_pane_id);
            self.sync_workspace_webviews(cx);
            self.persist_workspaces();
            return tab_id;
        }

        let pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".into());
        self.open_chat_tab_in_pane(&pane_id, session_id, title, cx)
    }

    pub fn open_chat_tab_in_pane(
        &mut self,
        pane_id: &str,
        session_id: impl Into<String>,
        title: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> String {
        let session_id = session_id.into();
        let tab_id = format!("chat:{session_id}");

        if let Some(leaf) = self
            .workspace_root
            .leaves()
            .iter()
            .find(|l| l.id == pane_id)
            && leaf.tabs.iter().any(|t| t.id() == tab_id)
        {
            workspace_ops::select_tab(&mut self.workspace_root, pane_id, &tab_id);
            self.active_pane_id = Some(pane_id.to_string());
            self.sync_workspace_webviews(cx);
            self.persist_workspaces();
            return tab_id;
        }

        // A known session stamps its project and provider verbatim — including explicit
        // None (No project) — so reopening never inherits the pane's project.
        // Only truly unknown sessions fall back to the pane.
        let known_session = self.sessions_iter().find(|s| s.id == session_id);
        let known_project_id = known_session.map(|s| self.workspace_key_for_header(s));
        let project_id = known_project_id
            .clone()
            .unwrap_or_else(|| self.pane_workspace_key(pane_id));
        let provider = known_session
            .and_then(|s| (!s.provider.is_empty()).then(|| s.provider.clone()))
            .or_else(|| self.provider_for_session(&session_id));
        if known_project_id.is_some()
            && let Some(state) = self.workspace_pane_states.get_mut(pane_id)
        {
            state.selected_project_id = project_id.clone();
        }

        let tab = WorkspaceTabConfig::Chat {
            session_id: session_id.clone(),
            title: title.into(),
            provider,
            project_id,
            last_active_at_ms: Some(chrono::Utc::now().timestamp_millis()),
        };
        workspace_ops::open_tab(&mut self.workspace_root, pane_id, tab);
        self.active_pane_id = Some(pane_id.to_string());
        self.sync_workspace_webviews(cx);
        self.persist_workspaces();
        format!("chat:{session_id}")
    }
}
