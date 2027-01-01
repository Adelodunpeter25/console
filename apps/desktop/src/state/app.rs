//! `ConsoleDesktopApp` — the single gpui entity owning all application state.
//!
//! This file keeps the struct definition and the bootstrap constructor;
//! domain handlers live in sibling modules (`projects`, `attachments`,
//! `errors`, `sessions`, `layout`, `run`) as additional `impl` blocks.

use crate::types::WorkspacePaneState;
use console_core::{AgentMessage, ApprovalMode, ConsoleClient, WorkspaceNode};
use console_ui::common::input::PromptHistoryEntry;
use console_ui::markdown::render::TranscriptSelection;
use console_ui::{
    CommandPalette, ComposerAttachmentPaste, ComposerEvent, ComposerInput, ContextMenuHandle,
    FloatingComposerState, GlobalSearchPanel, PickerTab, ProjectBrowsePalette, QuickOpenPalette,
    TranscriptView,
};
use gpui::{AppContext, Context, ListAlignment, ListState, Window, px};
use std::rc::Rc;

/// User prompts in a session, used to populate the composer's up-arrow
/// history. Shared by `sessions` and `run`. Each entry pairs the prompt text
/// with the full paths of any file mentions it carried, so recalling an
/// older prompt from history can rebuild its mention chips, plus the id of
/// the user message it became so the app can re-stage its image attachments.
pub(crate) fn user_prompt_history(turns: &[console_core::Turn]) -> Vec<PromptHistoryEntry> {
    turns
        .iter()
        .filter_map(|turn| match turn.user.as_ref() {
            Some(AgentMessage::User {
                id,
                content,
                context_files,
                source: None,
                ..
            }) => Some(PromptHistoryEntry::new(
                content.clone(),
                context_files.clone().unwrap_or_default(),
                id.clone(),
            )),
            _ => None,
        })
        .collect()
}

const SIDEBAR_DEFAULT_WIDTH: f32 = 260.0;

/// Shared with `layout` for clamping the sidebar's drag-resize width.
pub(crate) const SIDEBAR_MIN_WIDTH: f32 = 180.0;
/// Shared with `layout` for clamping the sidebar's drag-resize width.
pub(crate) const SIDEBAR_MAX_WIDTH: f32 = 520.0;

pub use super::types::{ConsoleDesktopApp, ImageFileState};

impl ConsoleDesktopApp {
    pub(crate) fn new(
        window: &mut Window,
        target: crate::window::WindowLaunchTarget,
        startup: crate::persistence::StartupState,
        cx: &mut Context<Self>,
    ) -> Self {
        let client = ConsoleClient::new(None);
        console_ui::chat::set_workspace_image_client(&client);
        console_ui::chat::set_html_render_client(&client);
        let ws_doc = startup.workspaces.clone();
        let mut project_workspace_roots = std::collections::HashMap::new();
        let mut project_active_panes = std::collections::HashMap::new();
        let mut persisted_bottom_terminals = std::collections::HashMap::new();
        let mut persisted_script_tabs = std::collections::HashMap::new();
        for ws in ws_doc.workspaces {
            let mut root = ws.root;
            // Never restore a workspace containing another folder's tabs
            // (heals saves written before folder-change partitioning).
            console_ui::workspace::ops::retain_project_tabs(&mut root, &ws.project_id);
            // The settings took over the window; a Settings tab saved by an
            // older build must not come back as one.
            console_ui::workspace::ops::retain_non_settings_tabs(&mut root);
            // Desks saved by an older build all shared one pane id, which made
            // pane state — drafts, staged comments, the loaded branch — bleed
            // between desks. Namespace each desk's panes under its key.
            let renames = console_core::namespace_pane_ids(&mut root, &ws.project_id);
            let active_pane_id = ws
                .active_pane_id
                .map(|pane_id| {
                    renames
                        .iter()
                        .find(|(old, _)| old == &pane_id)
                        .map(|(_, new)| new.clone())
                        .unwrap_or(pane_id)
                })
                .filter(|pane_id| root.leaves().iter().any(|leaf| leaf.id == *pane_id));
            if let Some(pane_id) = active_pane_id {
                project_active_panes.insert(ws.project_id.clone(), pane_id);
            }
            project_workspace_roots.insert(ws.project_id, root);
            if let Some(cwd) = ws.cwd {
                if let (Some(count), Some(active_idx)) =
                    (ws.bottom_terminal_tab_count, ws.bottom_terminal_active_idx)
                {
                    persisted_bottom_terminals.insert(cwd.clone(), (count, active_idx));
                }
                if let Some(script_tabs) = ws.script_tabs {
                    persisted_script_tabs.insert(cwd, script_tabs);
                }
            }
        }
        // The window frame, the sidebar layout, the workspace tree, the
        // servers and the drafts all come from one read of the state file.
        let layout = startup.layout.clone();

        let (
            sidebar_visible,
            sidebar_width,
            initial_selected_project_id,
            initial_root,
            initial_saved_window_state,
        ) = match &target {
            crate::window::WindowLaunchTarget::RestorePersisted => {
                let sb_visible = layout.sidebar_visible;
                let sb_width = if layout.sidebar_width.is_finite() && layout.sidebar_width > 0.0 {
                    layout
                        .sidebar_width
                        .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
                } else {
                    SIDEBAR_DEFAULT_WIDTH
                };
                let proj_id = layout.active_workspace_id.as_ref().and_then(|wid| {
                    if wid == "__default__" {
                        None
                    } else {
                        Some(wid.clone())
                    }
                });
                let root = proj_id
                    .as_ref()
                    .and_then(|pid| project_workspace_roots.get(&Some(pid.clone())).cloned())
                    .or_else(|| project_workspace_roots.get(&None).cloned())
                    .unwrap_or_else(|| WorkspaceNode::leaf("pane-main"));
                (sb_visible, sb_width, proj_id, root, startup.window)
            }
            crate::window::WindowLaunchTarget::Fresh { .. }
            | crate::window::WindowLaunchTarget::Session(_) => {
                let sb_visible = layout.sidebar_visible;
                let sb_width = if layout.sidebar_width.is_finite() && layout.sidebar_width > 0.0 {
                    layout
                        .sidebar_width
                        .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
                } else {
                    SIDEBAR_DEFAULT_WIDTH
                };
                (
                    sb_visible,
                    sb_width,
                    None,
                    WorkspaceNode::leaf("pane-main"),
                    None,
                )
            }
        };
        // Restore this workspace's remembered split focus when still present,
        // else the first leaf.
        let initial_active_pane_id = project_active_panes
            .get(&initial_selected_project_id)
            .cloned()
            .filter(|id| initial_root.leaves().iter().any(|leaf| &leaf.id == id))
            .or_else(|| initial_root.first_leaf().map(|l| l.id.clone()))
            .or_else(|| Some("pane-main".into()));
        let transcript_view = cx.new(TranscriptView::new);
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
        let session_rename_input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Rename session")
        });
        let snooze_custom_panel =
            cx.new(|cx| crate::state::snooze_custom::SnoozeCustomPanel::new(window, cx));
        let sidebar_search_input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Search sessions...")
        });
        let sidebar_filter_search = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Find project...")
        });
        // Search field inside the model picker popover. Cleared each time the
        // popover opens and focused a couple of frames later, once the deferred
        // popover subtree has joined the dispatch tree.
        let model_search = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Search models...")
        });
        // Search field in the Changes commit picker. App-owned so focus and text
        // survive the per-frame rebuild of the review tab.
        let changes_review_search = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Search commits...")
        });
        let entity = cx.entity().downgrade();
        {
            // GPUI has not inserted this entity yet, so the wiring must not
            // upgrade and read it while it is still under construction.
            let transcript_entity = entity.clone();
            transcript_view.update(cx, |transcript, _cx| {
                super::transcript_wiring::wire_preview_image(transcript, transcript_entity.clone());
                super::transcript_wiring::wire_view_subagent(transcript, transcript_entity.clone());
                super::transcript_wiring::wire_open_file_for_active_pane(
                    transcript,
                    transcript_entity.clone(),
                    client.fs.clone(),
                );
                super::transcript_wiring::wire_open_change_for_active_pane(
                    transcript,
                    transcript_entity.clone(),
                );
                super::transcript_wiring::wire_fork_for_active_pane(
                    transcript,
                    transcript_entity.clone(),
                );
                super::transcript_wiring::wire_cite_for_active_pane(transcript, transcript_entity);
            });
        }
        let sidebar_filter_menu = ContextMenuHandle::new(cx).on_toggle({
            let entity = entity.clone();
            move |open, _window, cx| {
                if open && let Some(app) = entity.upgrade() {
                    cx.defer(move |cx| {
                        if let Some(window) = cx.active_window() {
                            let _ = window.update(cx, |_, _window, cx| {
                                app.update(cx, |this, cx| {
                                    this.sidebar_filter_search
                                        .update(cx, |input, cx| input.clear(cx));
                                    cx.notify();
                                });
                            });
                        }
                    });
                }
            }
        });
        let model_menu = ContextMenuHandle::new(cx).on_toggle({
            let entity = entity.clone();
            let search = model_search.clone();
            move |open, window, cx| {
                if open {
                    if let Some(app) = entity.upgrade() {
                        cx.defer(move |cx| {
                            if let Some(window) = cx.active_window() {
                                let _ = window.update(cx, |_, _window, cx| {
                                    app.update(cx, |this, cx| {
                                        this.ensure_catalog_for_pane("pane-main", cx);
                                    });
                                });
                            }
                        });
                    }
                    // Start each open from an empty query and put focus in the
                    // filter box. The popover content is deferred, so the input
                    // is not in the dispatch tree until two frames after the
                    // toggle — the same cadence the command palette uses.
                    search.update(cx, |input, cx| input.clear(cx));
                    let focus = search.read(cx).focus();
                    let weak = entity.clone();
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |window, cx| {
                            let still_open = weak
                                .upgrade()
                                .is_some_and(|app| app.read(cx).model_menu.is_open());
                            if still_open {
                                window.focus(&focus, cx);
                            }
                        });
                    });
                }
            }
        });
        let project_menu = ContextMenuHandle::new(cx).on_toggle({
            let entity = entity.clone();
            move |open, _window, cx| {
                if open && let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| this.ensure_github_repos(cx));
                    cx.defer(move |cx| {
                        if let Some(window) = cx.active_window() {
                            let _ = window.update(cx, |_, window, cx| {
                                app.update(cx, |this, cx| this.branch_menu.close(window, cx));
                            });
                        }
                    });
                }
            }
        });
        let branch_menu = ContextMenuHandle::new(cx).on_toggle({
            let entity = entity.clone();
            move |open, _window, cx| {
                if open && let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        let session_cwd = this
                            .active_session_for_pane("pane-main")
                            .and_then(|sid| this.sessions_iter().find(|s| s.id == sid))
                            .map(|s| s.cwd.clone())
                            .filter(|cwd| !cwd.is_empty());
                        let target_cwd = session_cwd.or_else(|| {
                            this.selected_project_for_pane("pane-main")
                                .map(|project| project.path)
                        });
                        if let Some(cwd) = target_cwd {
                            this.reload_branches_for_pane("pane-main".to_string(), cwd, cx);
                        }
                    });
                    cx.defer(move |cx| {
                        if let Some(window) = cx.active_window() {
                            let _ = window.update(cx, |_, window, cx| {
                                app.update(cx, |this, cx| this.project_menu.close(window, cx));
                            });
                        }
                    });
                }
            }
        });
        let usage_menu = ContextMenuHandle::new(cx).on_toggle({
            let entity = entity;
            move |open, _window, cx| {
                if open && let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        let session_id = this
                            .active_session_for_pane("pane-main")
                            .unwrap_or_default();
                        this.maybe_fetch_usage(&session_id, cx);
                        this.fetch_context_usage(&session_id, cx);
                    });
                }
            }
        });
        let thinking_menu = ContextMenuHandle::new(cx);

        let subagents_menu = ContextMenuHandle::new(cx);
        let shells_menu = ContextMenuHandle::new(cx);
        let automations_menu = ContextMenuHandle::new(cx);

        let drafts = std::collections::HashMap::new();
        let sidebar_draft_ids = std::collections::HashSet::new();

        let drafts_quit_subscription = cx.on_app_quit(|this, cx| {
            this.flush_state_for_exit();
            // Layout is already on disk; a slow server can only cost the
            // draft wait, never the state file.
            this.flush_drafts_for_shutdown();
            this.snapshot_visible_pane_scrolls(cx);
            this.persist_transcript_scroll();
            crate::persistence::store::flush();
            async move {}
        });

        let subscriptions = vec![
            drafts_quit_subscription,
            cx.observe_window_activation(window, |this, window, cx| {
                this.is_window_active = window.is_window_active();
                if this.is_window_active {
                    // A window that was away for a while has stale sockets;
                    // restart its streams instead of waiting for the idle
                    // timeout to call them an outage.
                    let away = this
                        .last_inactive
                        .take()
                        .and_then(|at| at.elapsed().ok())
                        .is_some_and(|away| away >= std::time::Duration::from_secs(20));
                    let needs_check = this.environments.iter().any(|env| {
                        matches!(
                            console_core::connections::shared().status(&env.id),
                            console_core::ServerStatus::Offline
                                | console_core::ServerStatus::Reconnecting
                        )
                    });
                    if away || needs_check {
                        // Restarting streams is not needed to draw the frame
                        // that just came back; let it paint first so the
                        // reconnect work cannot stall the window on return.
                        let entity = cx.entity().downgrade();
                        window.on_next_frame(move |_, cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, cx| {
                                    if this.is_window_active {
                                        this.reconnect_after_inactivity(cx);
                                    }
                                });
                            }
                        });
                    }
                    // The chat in front of the user is seen the moment the
                    // window returns, whatever finished while they were away.
                    // Reading it clears its own banner; the banners of chats
                    // the user has not opened stay until they are.
                    this.report_read_for_shown_chats(cx);
                } else {
                    this.last_inactive = Some(std::time::SystemTime::now());
                }
                cx.notify();
            }),
            cx.subscribe(&composer_input, |this, input, event: &ComposerEvent, cx| {
                match event {
                    ComposerEvent::Submit(prompt, context_files) => {
                        // The main composer belongs to "pane-main" even when
                        // another split holds focus; pin the pane before
                        // submitting so attachments and run state resolve
                        // against the chat this input is mounted in.
                        let context_files = context_files.clone();
                        let pane_id = "pane-main".to_string();
                        let prompt = this.prompt_with_staged_comments(&pane_id, prompt, cx);
                        if prompt.trim().is_empty() {
                            return;
                        }
                        this.reveal_chat_for_pane(&pane_id, cx);
                        this.active_pane_id = Some(pane_id.clone());
                        this.selected_session_id = this.active_session_for_pane(&pane_id);
                        if this.is_active_session_running_for_pane(&pane_id) {
                            let attachments = this.attachments_for_pane(&pane_id).to_vec();
                            let annotations = this.annotations_for_pane(&pane_id).to_vec();
                            this.queue_prompt_for_pane(
                                pane_id,
                                prompt,
                                attachments,
                                annotations,
                                context_files,
                                cx,
                            );
                            return;
                        }
                        let attachments = this.attachments_for_pane(&pane_id).to_vec();
                        let annotations = this.annotations_for_pane(&pane_id).to_vec();
                        this.submit_prompt_with_context(
                            prompt,
                            attachments,
                            annotations,
                            context_files,
                            cx,
                        );
                    }
                    ComposerEvent::SubmitSteer(prompt, context_files) => {
                        let pane_id = "pane-main".to_string();
                        let prompt = this.prompt_with_staged_comments(&pane_id, prompt, cx);
                        this.active_pane_id = Some(pane_id.clone());
                        this.selected_session_id = this.active_session_for_pane(&pane_id);
                        this.submit_steer_for_pane(pane_id, prompt, context_files.clone(), cx);
                    }
                    ComposerEvent::Edited => {
                        let input = input.read(cx);
                        let text = input.content().to_string();
                        let mentions = input.mentions().to_vec();
                        let session_id = this.active_session_for_pane("pane-main");
                        let attachments = this.attachments_for_pane("pane-main");
                        let annotations = this.annotations_for_pane("pane-main");
                        let changed = this.save_draft_for_session_with_context(
                            session_id.as_deref(),
                            &text,
                            &mentions,
                            &[],
                            &attachments,
                            &annotations,
                            cx,
                        );
                        if changed && let Some(session_id) = session_id {
                            this.schedule_draft_push(session_id, cx);
                        }
                    }
                    ComposerEvent::Focus => {
                        this.transcript_view
                            .update(cx, |transcript, cx| transcript.drop_selection(cx));
                        cx.notify();
                    }
                    // Backspace on an empty composer removes the last staged
                    // attachment, the chat idiom for discarding a chip.
                    ComposerEvent::BackspaceOnEmpty
                        if !this
                            .attachments_for_pane(
                                this.active_pane_id.as_deref().unwrap_or("pane-main"),
                            )
                            .is_empty() =>
                    {
                        let pane_id = this
                            .active_pane_id
                            .clone()
                            .unwrap_or_else(|| "pane-main".to_string());
                        if let Some(staged) = this.attachments.get_mut(&pane_id) {
                            super::types::rc_slice_edit(staged, |v| {
                                v.pop();
                            });
                            if staged.is_empty() {
                                this.attachments.remove(&pane_id);
                            }
                        }
                        cx.notify();
                    }
                    ComposerEvent::HistoryRecalled {
                        message_id,
                        is_draft,
                    } => {
                        this.restore_recalled_attachments(
                            "pane-main",
                            message_id.as_deref(),
                            *is_draft,
                            cx,
                        );
                    }
                    _ => {}
                }
            }),
            // Pasting an image (or image files) stages them as attachment
            // chips instead of inserting text. pane-main is the only
            // composer owned here; splits subscribe their own in
            // `ensure_workspace_pane_state` with their pane id captured.
            cx.subscribe(
                &composer_input,
                |this, _input, event: &ComposerAttachmentPaste, cx| {
                    this.stage_clipboard_attachments("pane-main", event.0.clone(), cx);
                },
            ),
            cx.subscribe(
                &composer_input,
                |this, _input, event: &console_ui::input::ComposerLargePaste, cx| {
                    this.stage_large_paste("pane-main", event.text.clone(), cx);
                },
            ),
            cx.subscribe(
                &composer_input,
                |this, _input, event: &console_ui::input::ComposerImagesRemoved, cx| {
                    this.remove_images_by_number("pane-main", &event.0, cx);
                },
            ),
            cx.subscribe(
                &composer_input,
                |this, _input, event: &console_ui::input::ComposerImagePreview, cx| {
                    this.preview_attachment("pane-main", event.0 - 1, cx);
                },
            ),
            cx.subscribe(
                &question_input,
                |this, _input, event: &ComposerEvent, cx| match event {
                    // Typing is repainted by the input entity itself; a full
                    // app render per keystroke only adds lag.
                    ComposerEvent::Edited => {}
                    ComposerEvent::Focus => cx.notify(),
                    ComposerEvent::Submit(answer, _) if !answer.trim().is_empty() => {
                        if let Some(session_id) = this.active_session_for_pane("pane-main") {
                            this.answer_pending_question_for_session(
                                session_id,
                                serde_json::Value::String(answer.trim().to_owned()),
                                cx,
                            );
                        }
                    }
                    _ => {}
                },
            ),
            // Re-render on every keystroke in the model picker search so the
            // filtered list follows the query. The field entity's own notify
            // only repaints the input; the list lives in the app's render.
            cx.subscribe(
                &model_search,
                |_this, _input, event: &ComposerEvent, cx| match event {
                    ComposerEvent::Edited | ComposerEvent::Focus => cx.notify(),
                    _ => {}
                },
            ),
            // The commit picker searches on the server, so typing debounces
            // into one query instead of one request per keystroke.
            cx.subscribe(
                &sidebar_filter_search,
                |_this, _input, event: &ComposerEvent, cx| match event {
                    ComposerEvent::Edited | ComposerEvent::Focus => cx.notify(),
                    _ => {}
                },
            ),
            cx.subscribe(
                &changes_review_search,
                |this, _input, event: &ComposerEvent, cx| {
                    if let ComposerEvent::Edited = event {
                        this.schedule_changes_review_search(cx);
                    }
                },
            ),
            cx.subscribe(
                &sidebar_search_input,
                |this, _input, event: &ComposerEvent, cx| match event {
                    ComposerEvent::Edited => {
                        let q = this.sidebar_search_input.read(cx).content().to_string();
                        this.on_sidebar_search_query_changed(q, cx);
                    }
                    ComposerEvent::Submit(..) => {
                        this.open_first_search_result(cx);
                    }
                    _ => {}
                },
            ),
        ];

        let client_for_palettes = client.clone();
        // A single card is open at a time; the shared prompt field is reused so
        // opening one comment never leaves a stale focus handle behind.
        let (file_comment_tx, file_comment_rx) = tokio::sync::mpsc::unbounded_channel();
        // Editor saves go out through the API; the channel keeps the
        // package's synchronous save handler from blocking on I/O.
        let (file_save_tx, file_save_rx) = tokio::sync::mpsc::unbounded_channel();
        // The browser suggestion source starts from the persisted history.
        crate::state::chrome_import::init_from_disk();
        // Focus the commit picker's search field two frames after its popover
        // opens: the panel is deferred, so the input is not in the dispatch
        // tree any earlier — and its arrow-key actions need it focused.
        let changes_review_menu = console_ui::primitives::ContextMenuHandle::new(cx).on_toggle({
            let search = changes_review_search.clone();
            move |open, window, cx| {
                if !open {
                    return;
                }
                let focus = search.read(cx).focus();
                window.on_next_frame(move |window, _| {
                    window.on_next_frame(move |window, cx| window.focus(&focus, cx));
                });
            }
        });
        let mut app = Self {
            client,
            transport: console_core::services::Transport,
            selected_session_id: None,
            session_rename_id: None,
            session_rename_input,
            snooze_custom_panel,
            chat_moves: Default::default(),
            move_chat_focus: cx.focus_handle(),
            sidebar_search_active: false,
            sidebar_search_query: String::new(),
            sidebar_search_input,
            changes_review_search,
            sidebar_search_task: None,
            palette_search_task: None,
            workspace_root: initial_root,
            project_workspace_roots,
            project_active_panes,
            workspaces_dirty: std::cell::Cell::new(false),
            last_workspaces_persist: std::cell::Cell::new(None),
            persisted_workspaces_bytes: std::cell::RefCell::new(None),
            sidebar_memo: std::cell::RefCell::new(None),
            session_layout_dirty: std::cell::Cell::new(false),
            last_session_layout_push: std::cell::Cell::new(None),
            session_layout_timer_pending: std::cell::Cell::new(false),
            session_layouts_pending: std::cell::RefCell::new(std::collections::HashSet::new()),
            session_layouts_restoring: std::cell::RefCell::new(std::collections::HashSet::new()),
            drafts_push_pending: std::collections::HashSet::new(),
            unsynced_drafts: std::collections::HashMap::new(),
            drafts_save_pending: std::collections::HashSet::new(),
            draft_push_generations: std::collections::HashMap::new(),
            pending_project_override: std::collections::HashMap::new(),
            active_pane_id: initial_active_pane_id,
            catalogs: std::collections::HashMap::new(),
            empty_catalog: Default::default(),
            catalog_request_seq: 0,
            selected_model: None,
            active_picker_tab: PickerTab::Favorites,
            approval_mode: ApprovalMode::default(),
            thinking_level: None,
            model_menu,
            thinking_menu,
            usage_menu,
            subagents_menu,
            shells_menu,
            automations_menu,
            selected_project_id: initial_selected_project_id,
            branches: Rc::from([]),
            branch_loaded: false,
            branch_is_git_repository: false,
            branch_pending: false,
            project_menu,
            branch_menu,
            transcript_view,
            workspace_pane_states: std::collections::HashMap::new(),
            pending_transcripts: std::collections::HashMap::new(),
            autocomplete_states: std::collections::HashMap::new(),
            transcript_scroll_positions: std::collections::HashMap::new(),
            transcript_scroll_save_pending: std::cell::Cell::new(false),
            transcript_pagination: std::collections::HashMap::new(),
            pagination_in_flight: std::collections::HashSet::new(),
            composer_input,
            question_input,
            attachments: std::collections::HashMap::new(),
            browser_annotations: std::collections::HashMap::new(),
            history_draft_attachments: std::collections::HashMap::new(),
            history_draft_annotations: std::collections::HashMap::new(),
            pending_questions: std::collections::HashMap::new(),
            answered_question_ids: std::collections::HashSet::new(),
            question_selected: std::collections::HashMap::new(),
            queued_prompts: std::collections::HashMap::new(),
            suggestions: std::collections::HashMap::new(),
            suggestions_from_bootstrap: std::collections::HashSet::new(),
            saved_prompts_by_server: std::collections::HashMap::new(),
            pills_scrolls: std::collections::HashMap::new(),
            agent_notices: std::collections::HashMap::new(),
            error_message: None,
            session_errors: std::collections::HashMap::new(),
            error_selection: TranscriptSelection::default(),
            error_generation: 0,
            zoomed_image: None,
            running_sessions: std::collections::HashMap::new(),
            wake_records: std::collections::HashMap::new(),
            wake_boundary_pushed_at: std::collections::HashMap::new(),
            run_last_seq: std::collections::HashMap::new(),
            unsent_prompts: std::collections::HashMap::new(),
            settling_runs: std::collections::HashSet::new(),
            image_uploads: std::collections::HashMap::new(),
            floating_uploads: std::collections::HashMap::new(),
            session_run_tokens: std::collections::HashMap::new(),
            session_run_panes: std::collections::HashMap::new(),
            stream_render_pending: std::collections::HashMap::new(),
            sidebar_visible,
            sidebar_width,
            right_sidebar_terminals_by_cwd: std::collections::HashMap::new(),
            persisted_bottom_terminals,
            persisted_script_tabs,
            project_scripts_by_project: std::collections::HashMap::new(),
            project_script_streams: std::collections::HashMap::new(),
            project_script_stream_seq: 0,
            active_project_shortcuts: std::collections::HashMap::new(),
            device_views: std::collections::HashMap::new(),
            computer_views: std::collections::HashMap::new(),
            agent_browser_views: std::collections::HashMap::new(),
            agent_browser_tabs: std::collections::HashMap::new(),
            agent_browser_tabs_fetched_at: std::collections::HashMap::new(),
            agent_browser_previews: std::collections::HashMap::new(),
            forwarded_ports_by_server: std::collections::HashMap::new(),
            ports_menu_handle: console_ui::ContextMenuHandle::new(cx),
            menubar_file_menu: console_ui::ContextMenuHandle::new(cx),
            menubar_edit_menu: console_ui::ContextMenuHandle::new(cx),
            new_split_pane: None,
            zoomed_panes: std::collections::HashSet::new(),
            new_tab_menus: std::collections::HashMap::new(),
            file_tree_nodes: Rc::from([]),
            file_tree_loading: false,
            file_tree_fetch_generation: 0,
            file_preview_kinds: std::collections::HashMap::new(),
            working_changes: Rc::from([]),
            git_badges: Rc::new(std::collections::HashMap::new()),
            file_tree_fs_watch: None,
            file_tree_git_watch: None,
            automations_by_server: std::collections::HashMap::new(),
            webhooks_by_server: std::collections::HashMap::new(),
            fs_tree_fetch_pending: false,
            file_tree_fetch_inflight: None,
            file_tree_fetch_queued: false,
            file_tree_fetched_at: None,
            file_tree_signature: None,
            file_tree_fs_live: false,
            changes_review_data: std::collections::HashMap::new(),
            changes_review_selection: std::collections::HashMap::new(),
            changes_review_status: std::collections::HashMap::new(),
            changes_review_errors: std::collections::HashMap::new(),
            changes_review_status_watch: None,
            changes_review_commit_files: std::collections::HashMap::new(),
            changes_review_diffs: std::collections::HashMap::new(),
            changes_review_diff_errors: std::collections::HashSet::new(),
            changes_review_diff_loading: std::collections::HashSet::new(),
            changes_review_rows_loading: std::collections::HashSet::new(),
            changes_review_commits: std::collections::HashMap::new(),
            changes_review_more: std::collections::HashMap::new(),
            changes_review_paging: std::collections::HashSet::new(),
            changes_review_commit_list: std::collections::HashMap::new(),
            changes_review_query: String::new(),
            changes_review_search_seq: 0,
            changes_review_menu,
            changes_review_commit_watch: None,
            file_tree_data: std::collections::HashMap::new(),
            file_tree_expanded: std::collections::HashMap::new(),
            file_tree_scrolls: std::collections::HashMap::new(),
            changes_review_expanded: std::collections::HashMap::new(),
            file_tree_selected_path: None,
            file_tree_reveal_path: None,
            session_subagents: std::collections::HashMap::new(),
            session_pull_requests: std::collections::HashMap::new(),
            session_pull_requests_fetched_at: std::collections::HashMap::new(),
            session_pull_requests_loading: std::collections::HashSet::new(),
            session_background_work: std::collections::HashMap::new(),
            open_file_contents: std::collections::HashMap::new(),
            open_file_versions: std::collections::HashMap::new(),
            open_file_version_counter: 0,
            open_file_errors: std::collections::HashMap::new(),
            open_image_contents: std::collections::HashMap::new(),
            open_media_contents: std::collections::HashMap::new(),
            file_media_views: std::collections::HashMap::new(),
            svg_preview_mode: std::collections::HashMap::new(),
            open_diff_contents: std::collections::HashMap::new(),
            viewer_list_states: std::collections::HashMap::new(),
            viewer_scrollbar_states: std::collections::HashMap::new(),
            viewer_editor_views: std::collections::HashMap::new(),
            viewer_editor_subscriptions: std::collections::HashMap::new(),
            dirty_file_paths_cache: std::collections::HashMap::new(),
            viewer_file_etags: std::collections::HashMap::new(),
            file_save_tx,
            file_saves_in_flight: std::collections::HashSet::new(),
            file_saves_pending: std::collections::HashSet::new(),
            file_closes_awaiting_save: std::collections::HashMap::new(),
            pending_file_line: std::collections::HashMap::new(),

            file_comment_tx,
            viewer_diff_views: std::collections::HashMap::new(),
            viewer_cached_markdown_views: std::collections::HashMap::new(),
            viewer_markdown_selections: std::collections::HashMap::new(),
            sidebar_list_state: ListState::new(0, ListAlignment::Top, px(55.0)),
            sidebar_resize_start: None,
            split_resize: None,
            saved_window_state: initial_saved_window_state,
            pending_window_state: None,
            last_window_poll: None,
            command_palette: cx.new(|cx| CommandPalette::new(window, cx)),
            tab_palette: cx.new(|cx| CommandPalette::new(window, cx)),
            quick_open_palette: cx
                .new(|cx| QuickOpenPalette::new(client_for_palettes.clone(), window, cx)),
            global_search_panel: cx
                .new(|cx| GlobalSearchPanel::new(client_for_palettes.clone(), window, cx)),
            project_browse_palette: cx
                .new(|cx| ProjectBrowsePalette::new(client_for_palettes.clone(), window, cx)),
            floating_composer: {
                let entity = cx.entity().downgrade();
                FloatingComposerState::new(window, cx, move |_window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| this.ensure_github_repos(cx));
                    }
                })
            },
            floating_restoring: false,
            terminals: std::collections::HashMap::new(),
            browser_views: std::collections::HashMap::new(),
            artifact_urls: std::collections::HashMap::new(),
            auth: cx.new(|_| super::auth::ProviderAuthSettings::default()),
            github: cx.new(|_| super::GithubSettings::default()),
            github_repos: None,
            github_repos_loading: false,
            github_repos_error: None,
            github_repos_loaded: false,
            github_repos_generation: 0,
            repo_task_cloning: None,
            provider_credentials: cx.new(|_| super::ProviderCredentialSettings::default()),
            stt: cx.new(|_| super::SttSettings::default()),
            stt_recorder: None,
            stt_recording_pane: None,
            stt_recording_session: None,
            stt_recording_started_at: None,
            stt_recording_secs: 0,
            stt_waveform: Rc::from([]),
            stt_waveform_level: 0.02,
            stt_transcribing: false,
            stt_mic_error: None,
            stt_mic_error_generation: 0,
            account: cx.new(|_| super::account::AccountState::default()),
            login_inputs: super::account::LoginInputs::new(window, cx),
            integrations: cx.new(|_| super::IntegrationSettings::default()),
            usage_reports: None,
            usage_loading: false,
            usage_show_stats: false,
            usage_stats: None,
            usage_stats_days: 30,
            usage_stats_loading: false,
            chrome: cx.new(|_| super::ChromeImportSettings::default()),
            update: cx.new(|_| super::updates::UpdateSettings::default()),
            usage_last_fetched: None,
            context_usage: std::collections::HashMap::new(),
            environments: Vec::new(),
            env_probes: std::collections::HashMap::new(),
            sessions_by_env: std::collections::HashMap::new(),
            projects_by_env: std::collections::HashMap::new(),
            sidebar_env_filter: None,
            sidebar_project_filter: std::collections::HashSet::new(),
            sidebar_filter_search,
            selected_server_id: None,
            last_chat_server_id: None,
            pull_requests_server_id: None,
            pull_requests_filters: None,
            last_chat_project_id: None,
            bus_streams: std::collections::HashMap::new(),
            bus_cursors: std::collections::HashMap::new(),
            bus_versions: std::collections::HashMap::new(),
            session_env_hint: std::collections::HashMap::new(),
            answered_servers: std::collections::HashSet::new(),
            partial_session_lists: std::collections::HashSet::new(),
            pending_chat_loads: std::collections::HashSet::new(),
            chat_load_retried: std::collections::HashSet::new(),
            session_reload_inflight: std::collections::HashSet::new(),
            session_reload_queued: std::collections::HashSet::new(),
            session_reload_retry: std::collections::HashSet::new(),
            session_header_refresh: std::collections::HashMap::new(),
            bus_header_servers: std::collections::HashSet::new(),
            list_save_pending: std::collections::HashSet::new(),
            boot_server_id: None,
            open_when_listed: None,
            transcript_refresh_inflight: std::collections::HashSet::new(),
            transcript_refresh_queued: std::collections::HashSet::new(),
            transcript_refresh_missed: std::collections::HashSet::new(),
            file_changes_refresh_inflight: std::collections::HashSet::new(),
            file_changes_refresh_queued: std::collections::HashSet::new(),
            sidebar_filter_menu,
            settings_server_menu: console_ui::primitives::ContextMenuHandle::new(cx),
            session_layouts_cache: std::collections::HashMap::new(),
            deleted_sessions: Vec::new(),
            emptying_trash: false,
            trash_error: None,
            settings_view: None,
            settings_open: false,
            pull_requests_view: None,
            pull_request_views: std::collections::HashMap::new(),
            pull_requests_open: false,
            new_project_dialog_handle: None,
            file_browser_window_handle: None,
            new_project_dialog_view: None,
            main_window_handle: Some(window.window_handle()),
            is_main_window: matches!(&target, crate::window::WindowLaunchTarget::RestorePersisted),
            drafts,
            sidebar_draft_ids,
            sidebar_sections: super::SidebarSections::new(
                layout.collapsed_projects.iter().cloned(),
                layout.pinned_collapsed,
                layout.workspaces_collapsed,
            ),
            is_window_active: window.is_window_active(),
            last_inactive: None,
            _subscriptions: subscriptions,
        };

        // Remaining font weights register after the first frame is presented,
        // keeping ~1.7MB of TTF parsing off the startup path (once per
        // process; secondary windows share the text system).
        window.on_next_frame(move |_, cx| {
            crate::assets::register_remaining_fonts_once(cx);
        });

        // Remembered transcript scroll positions, so a chat reopens where it
        // was left rather than at the top.
        app.seed_transcript_scroll_positions(startup.transcript_scroll.as_ref());
        app.load_account_session(cx);
        // Minimal startup fetch first, so connections rebuilt by
        // init_environments can mint tokens at once. It also settles the gate
        // the first session loads wait on. The full refresh follows.
        app.prime_startup_servers(cx);
        app.init_environments(startup.environments.clone(), cx);
        app.pair_from_environment(window, cx);
        if app.is_signed_in(cx) {
            app.refresh_account(cx);
        }
        app.start_browser_route(cx);
        app.start_account_token_loop(cx);
        app.start_route_recheck_loop(cx);
        app.start_account_status_loop(cx);
        app.start_presence_loop(cx);

        app.init_notifications(cx);

        app.wire_palette_callbacks(cx);
        app.wire_floating_composer_input(cx);
        app.init_file_comments(file_comment_rx, cx);
        app.init_file_saves(file_save_rx, cx);

        app.workspace_pane_states.insert(
            "pane-main".to_string(),
            WorkspacePaneState {
                transcript_view: app.transcript_view.clone(),
                composer_input: app.composer_input.clone(),
                question_input: app.question_input.clone(),
                selected_model: app.selected_model.clone(),
                active_picker_tab: app.active_picker_tab.clone(),
                approval_mode: app.approval_mode,
                thinking_level: app.thinking_level,
                model_menu: app.model_menu.clone(),
                thinking_menu: app.thinking_menu.clone(),
                usage_menu: app.usage_menu.clone(),
                subagents_menu: app.subagents_menu.clone(),
                shells_menu: app.shells_menu.clone(),
                automations_menu: app.automations_menu.clone(),
                selected_project_id: app.selected_project_id.clone(),
                branches: app.branches.clone(),
                branch_loaded: app.branch_loaded,
                branch_is_git_repository: app.branch_is_git_repository,
                branch_cwd: None,
                branch_request_seq: 0,
                branch_pending: app.branch_pending,
                project_menu: app.project_menu.clone(),
                branch_menu: app.branch_menu.clone(),
                model_search,
                loaded_session_id: None,
                comments_project: None,
                file_comments: Vec::new(),
                pending_staged_comments: Vec::new(),
                next_file_comment_id: 1,
                tab_strip_follow: console_ui::workspace::TabStripFollow::new(),
            },
        );

        app.load_saved_drafts();
        let initial_session = app.active_session_for_pane("pane-main");
        app.restore_draft_for_pane("pane-main", initial_session.as_deref(), cx);

        app.bootstrap_backend(target, cx);

        // Port forwards can be created by the agent or another client. Keep the
        // title-bar popover synchronized without repeatedly probing the server.
        app.sync_bus_streams(cx);

        app
    }
}
