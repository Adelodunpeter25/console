//! `ConsoleDesktopApp` state schema and supporting types.
//!
//! All application state struct definitions live in this single file so any
//! new state field or sub-state can be added and reviewed in one place.

use console_core::{
    ApprovalMode, AskQuestionRequest, ConsoleClient, GitBranchInfo, ImageAttachment, ProjectInfo,
    Prompt, QueuedPrompt, SelectedModel, SessionListItem, ThinkingLevel, WorkspaceNode,
};
use console_ui::markdown::render::TranscriptSelection;
use console_ui::terminal::TerminalView;
use console_ui::{
    CommandPalette, ComposerInput, ContextMenuHandle, FloatingComposerState, GlobalSearchPanel,
    PickerTab, ProjectBrowsePalette, QuickOpenPalette, TranscriptView,
};
use gpui::{Entity, ListState, Subscription};
use std::rc::Rc;

use crate::persistence;
use crate::types::WorkspacePaneState;

#[derive(Clone)]
pub struct WorkspaceTerminalState {
    pub terminals: Vec<(usize, Entity<TerminalView>)>,
    pub active_idx: usize,
    /// Open script log tabs, keyed by script id.
    pub script_logs: Vec<String>,
    /// None selects a terminal; Some selects a script log id.
    pub active_script_log: Option<String>,
}

#[derive(Clone, Debug)]
pub enum ImageFileState {
    Loading,
    Loaded {
        image: std::sync::Arc<gpui::Image>,
        w: Option<u32>,
        h: Option<u32>,
        size_bytes: u64,
        mime: String,
    },
    Failed {
        message: String,
    },
    Blocked {
        title: String,
        message: String,
    },
}

/// What the file tab needs to render a video/audio/PDF/details file: the
/// probed media metadata plus the media URL's kind. `media_url` is filled in
/// when the view entity is created (needs the auth token, which is async).
#[derive(Clone, Debug)]
pub struct FileMediaDetails {
    /// `None` for `Details` files: they get the metadata card, not a player.
    pub kind: Option<console_ui::MediaFileKind>,
    /// Server mime label from the media probe, or a coarse label for details
    /// files ("Archive", "Executable", ...).
    pub mime_label: String,
    pub size_bytes: Option<u64>,
}

impl FileMediaDetails {
    /// Whether this file gets a player (`Video`/`Audio`/`Pdf`) or the details
    /// card (`Details`).
    pub fn player_kind(&self) -> Option<console_ui::MediaFileKind> {
        self.kind
    }

    /// Coarse label for a `Details` file kind, derived from its extension.
    pub fn details_label(path: &str) -> String {
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "jar" | "war" => {
                "Archive".to_string()
            }
            "exe" | "dll" | "so" | "dylib" | "a" | "o" | "obj" | "bin" | "iso" | "dmg" | "pkg"
            | "deb" | "rpm" | "apk" | "ipa" | "node" => "Executable".to_string(),
            "ttf" | "otf" | "woff" | "woff2" | "eot" => "Font".to_string(),
            "wasm" => "WebAssembly".to_string(),
            "psd" => "Photoshop".to_string(),
            "db" | "sqlite" | "sqlite3" => "Database".to_string(),
            "class" | "pyc" => "Compiled".to_string(),
            _ => ext.to_uppercase(),
        }
    }
}

/// A line range picked from an editor's comment gutter. Paths are absolute
/// when they arrive and become project-relative in the chat prompt.
#[derive(Clone, Debug)]
pub(crate) struct FileCommentRequest {
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    /// Picked on a removed diff row: the lines number the pre-change file.
    pub old_side: bool,
}

/// A save handed off by an editor's save handler.
///
/// The handler itself is synchronous (the package's `SaveHandler` contract),
/// so it only enqueues here and returns `SaveStatus::Deferred`; the host task
/// owns the API call and reports back with `EditorState::mark_saved`. `text`
/// already carries the document's line ending — send it verbatim.
#[derive(Clone, Debug)]
pub(crate) struct FileSaveRequest {
    pub path: String,
    pub text: String,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InMemoryDraftMention {
    pub start: usize,
    pub end: usize,
    pub path: String,
    pub label: Option<String>,
}

#[derive(Clone, Debug)]
pub struct InMemoryDraft {
    pub prompt: String,
    pub updated_at: i64,
    pub mentions: Vec<InMemoryDraftMention>,
    pub context_files: Vec<String>,
    pub attachments: Vec<console_core::ImageAttachment>,
    pub annotations: Vec<console_core::BrowserElementAnnotation>,
    pub floating: Option<console_proto::FloatingDraftChoices>,
}

pub struct ConsoleDesktopApp {
    pub client: ConsoleClient,
    /// Streaming plumbing shared by every surface (start/attach run, watch
    /// streams, terminal spawn). See [`console_core::services::Transport`].
    pub transport: console_core::services::Transport,
    pub selected_session_id: Option<String>,
    /// Session currently being renamed inline in the sidebar.
    pub(crate) session_rename_id: Option<String>,
    pub(crate) session_rename_input: Entity<ComposerInput>,
    pub(crate) snooze_custom_panel: Entity<crate::state::snooze_custom::SnoozeCustomPanel>,
    /// Moving chats to other servers, and its open dialog.
    pub(crate) chat_moves: crate::state::ChatMoves,
    pub(crate) move_chat_focus: gpui::FocusHandle,
    pub sidebar_search_active: bool,
    pub sidebar_search_query: String,
    pub(crate) sidebar_search_input: Entity<ComposerInput>,
    /// Search field in the Changes commit picker. App-owned so focus and text
    /// survive the per-frame rebuild of the review tab.
    pub(crate) changes_review_search: Entity<ComposerInput>,
    pub(crate) sidebar_search_task: Option<gpui::Task<()>>,
    pub(crate) palette_search_task: Option<gpui::Task<()>>,
    /// The workspace pane tree (tabs, splits). Starts as a single leaf.
    pub workspace_root: WorkspaceNode,
    /// Cached workspace pane trees per project (keyed by Some(project_id) or None for no-project chats).
    pub(crate) project_workspace_roots: std::collections::HashMap<Option<String>, WorkspaceNode>,
    /// Focused pane per workspace (keyed like `project_workspace_roots`), so
    /// splits keep their focus across workspace switches and restarts.
    pub(crate) project_active_panes: std::collections::HashMap<Option<String>, String>,
    /// Throttle state for workspace.json writes (see `persist_workspaces`).
    /// Interior mutability keeps the `&self` call sites unchanged.
    pub(crate) workspaces_dirty: std::cell::Cell<bool>,
    pub(crate) last_workspaces_persist: std::cell::Cell<Option<std::time::Instant>>,
    pub(crate) persisted_workspaces_bytes: std::cell::RefCell<Option<Vec<u8>>>,
    pub(crate) sidebar_memo: std::cell::RefCell<
        Option<(
            super::environments::SidebarKey,
            super::environments::MergedSidebarData,
        )>,
    >,
    /// The tab tree changed since the chat's layout last went to its server.
    /// Set by `persist_workspaces`, flushed from the render loop.
    pub(crate) session_layout_dirty: std::cell::Cell<bool>,
    pub(crate) last_session_layout_push: std::cell::Cell<Option<std::time::Instant>>,
    pub(crate) session_layout_timer_pending: std::cell::Cell<bool>,
    /// Chats whose newest layout the server has not confirmed yet. While a chat
    /// is in here, a server copy of it is older than what is on screen and must
    /// not replace it.
    pub(crate) session_layouts_pending:
        std::cell::RefCell<std::collections::HashSet<(String, String)>>,
    /// Chats whose saved layout is being fetched. Until it lands, what is on
    /// screen is a blank starting tree, and sending that would replace the real
    /// layout on the server before it was ever read.
    pub(crate) session_layouts_restoring:
        std::cell::RefCell<std::collections::HashSet<(String, String)>>,
    /// Sessions with a debounced server draft push in flight.
    pub(crate) drafts_push_pending: std::collections::HashSet<String>,
    /// Drafts (and clears) the server has not confirmed, kept on disk until it has.
    pub(crate) unsynced_drafts:
        std::collections::HashMap<String, crate::persistence::drafts::SavedDraft>,
    /// Drafts whose next write to disk is already scheduled.
    pub(crate) drafts_save_pending: std::collections::HashSet<String>,
    /// Bumped on every `schedule_draft_push` so a stale debounce task stands down (trailing debounce). Keyed by session/draft key.
    pub(crate) draft_push_generations: std::collections::HashMap<String, u64>,
    /// User-picked folder per session awaiting server confirmation
    /// (`Some(pid)` = moved, `None` = cleared to No project). Reopens honor
    /// this over a possibly stale server header (see `sync_project_...`).
    pub(crate) pending_project_override: std::collections::HashMap<String, Option<String>>,
    /// The pane currently holding focus.
    pub active_pane_id: Option<String>,
    /// Each server's providers, models and favorites, keyed by server id.
    pub(crate) catalogs: std::collections::HashMap<String, super::providers::ModelCatalog>,
    /// Stands in for a server with no catalog yet. One shared value, so its
    /// parts compare equal from frame to frame.
    pub(crate) empty_catalog: super::providers::ModelCatalog,
    pub(crate) catalog_request_seq: u64,
    pub selected_model: Option<SelectedModel>,
    pub active_picker_tab: PickerTab,
    pub approval_mode: ApprovalMode,
    pub thinking_level: Option<ThinkingLevel>,
    pub model_menu: ContextMenuHandle,
    pub thinking_menu: ContextMenuHandle,
    pub usage_menu: ContextMenuHandle,
    /// Anchors the subagents popover to this pane's subagents pill.
    pub subagents_menu: ContextMenuHandle,
    /// Anchors the shells popover to this pane's shells pill.
    pub shells_menu: ContextMenuHandle,
    /// Anchors the automations & webhooks popover to this pane's pill.
    pub automations_menu: ContextMenuHandle,
    pub selected_project_id: Option<String>,
    pub branches: Rc<[GitBranchInfo]>,
    pub branch_loaded: bool,
    pub branch_is_git_repository: bool,
    pub branch_pending: bool,
    pub project_menu: ContextMenuHandle,
    pub branch_menu: ContextMenuHandle,
    /// Main-pane compatibility handles; additional panes keep independent
    /// entities in `workspace_pane_states`.
    pub transcript_view: Entity<TranscriptView>,
    pub(crate) workspace_pane_states: std::collections::HashMap<String, WorkspacePaneState>,
    /// Transcripts created for panes before their first render (when `Window` is not yet available).
    pub(crate) pending_transcripts: std::collections::HashMap<String, Entity<TranscriptView>>,
    /// Pane-scoped slash-command and file-reference autocomplete state.
    pub(crate) autocomplete_states:
        std::collections::HashMap<String, super::autocomplete::PaneAutocompleteState>,
    /// Per-session logical transcript positions, retained while switching tabs.
    pub(crate) transcript_scroll_positions: std::collections::HashMap<
        String,
        crate::state::transcript_scroll::TranscriptScrollPosition,
    >,
    /// True while a debounced write of the scroll positions is queued.
    pub(crate) transcript_scroll_save_pending: std::cell::Cell<bool>,
    pub(crate) transcript_pagination:
        std::collections::HashMap<String, crate::state::pagination::SessionPaginationState>,
    pub(crate) pagination_in_flight: std::collections::HashSet<String>,
    pub composer_input: Entity<ComposerInput>,
    pub question_input: Entity<ComposerInput>,
    /// staged composer images keyed by pane. Values are `Rc` so per-frame
    /// renders clone a refcount instead of megabyte base64 payloads.
    pub attachments: std::collections::HashMap<String, Rc<[ImageAttachment]>>,
    /// Staged browser element annotations keyed by pane (plan §8.4 C).
    /// Parallel to `attachments` rather than a mixed enum, so chips,
    /// drafts, and queue threading stay type-specific.
    pub browser_annotations:
        std::collections::HashMap<String, Rc<[console_core::BrowserElementAnnotation]>>,
    /// Composer history recall swaps the staged chips as the user steps
    /// through past prompts, so the chips that were staged before stepping
    /// back are parked here and restored when they step forward onto the
    /// uncommitted draft again. Keyed by pane; removed once navigation ends.
    pub(crate) history_draft_attachments: std::collections::HashMap<String, Rc<[ImageAttachment]>>,
    pub(crate) history_draft_annotations:
        std::collections::HashMap<String, Rc<[console_core::BrowserElementAnnotation]>>,
    /// Run-derived interactive and display state. All of these are keyed by
    /// session id (not pane id) so a run's question and notices stay attached
    /// to the chat that owns the run. Switching a
    /// pane to another chat surfaces that chat's state instead of leaking the
    /// background run's state onto it.
    pub pending_questions: std::collections::HashMap<String, AskQuestionRequest>,
    /// Request ids already answered locally. A bootstrap fetched before the
    /// answer landed can still list the question and must not revive it.
    pub answered_question_ids: std::collections::HashSet<String>,
    pub question_selected: std::collections::HashMap<String, std::collections::HashSet<String>>,
    /// Staged next-turn prompt per session, persisted on the server and
    /// broadcast as `queueUpdated` via SSE.
    pub queued_prompts: std::collections::HashMap<String, Vec<QueuedPrompt>>,
    /// Follow-up prompt chips per session, pushed once a run settles. Never
    /// persisted; dropped on typing, sending, or the next run.
    pub suggestions: std::collections::HashMap<String, Vec<String>>,
    /// Chats whose suggestions came with their bootstrap since the event
    /// streams last dropped, so a stream connect need not ask again.
    pub suggestions_from_bootstrap: std::collections::HashSet<String>,
    /// Saved prompts by server. Chips read these without a request per render.
    pub saved_prompts_by_server: std::collections::HashMap<String, Rc<[Prompt]>>,
    /// Horizontal scroll state of each pane's pills row, kept across
    /// renders so the edge fades know which way there is more to scroll.
    pub pills_scrolls: std::collections::HashMap<String, gpui::ScrollHandle>,
    pub agent_notices: std::collections::HashMap<String, String>,
    /// App-level error banner (not tied to any chat); shown in every pane.
    pub error_message: Option<super::errors::BannerError>,
    /// Chat-owned error banners keyed by session id (mirrors `agent_notices`),
    /// rendered only in panes whose active tab shows that session.
    pub session_errors: std::collections::HashMap<String, super::errors::BannerError>,
    pub error_selection: TranscriptSelection,
    /// Monotonic token so a stale auto-dismiss timer never clears a newer error.
    pub(crate) error_generation: u64,
    /// The open image preview. It owns its zoom and pan, so dragging and
    /// scrolling never re-render the app.
    pub zoomed_image: Option<Entity<console_ui::ImageViewer>>,
    /// Sessions with a locally active run, keyed by session id. The value is
    /// the Unix seconds when the run began, used by the sidebar's live
    /// Working-for label until the next canonical session refresh. A session is
    /// running iff it is present in this map. Keying by session (not pane)
    /// keeps a run's status attached to the chat that owns it, so switching a
    /// pane to a different chat never transfers the working indicator or
    /// streamed text.
    pub running_sessions: std::collections::HashMap<String, i64>,
    /// Recorded `backgroundWorkContinue` frames per session. Drives wake-turn
    /// run-boundary reconstruction after history reloads and the wake-time
    /// timer seed on `resumed` re-attach. FIFO-capped per session.
    pub wake_records: std::collections::HashMap<String, Vec<console_core::WakeRecord>>,
    /// Last transcript boundary push per session, keyed like `wake_records`.
    /// `backgroundWorkContinue` may be missed by a re-attaching client (the hub
    /// only replays with `?since=`), so resume-attach pushes the boundary
    /// itself; this timestamp dedupes against the live push.
    pub wake_boundary_pushed_at: std::collections::HashMap<String, i64>,
    /// Monotonic token per session incremented on each prompt submission.
    /// Ensures out-of-order or late settling calls cannot overwrite newer runs.
    pub session_run_tokens: std::collections::HashMap<String, u64>,
    /// The pane each session's run stream is attached to. A re-attach into a
    /// different pane (a desk switch re-homed the chat mid-run) must replace
    /// the stream, or the run keeps painting into a transcript nobody renders.
    pub session_run_panes: std::collections::HashMap<String, String>,
    /// Last hub sequence seen on a session's run stream. A re-attach resumes
    /// from it (`?since=`) instead of replaying the whole buffer; the server
    /// answers a cursor that fell out of its buffer with a reset frame.
    pub run_last_seq: std::collections::HashMap<String, u64>,
    /// The last prompt of each chat that failed to send, so sending it again
    /// unchanged reuses its id and the server can tell it is the same one.
    pub(crate) unsent_prompts: std::collections::HashMap<String, console_core::RunPromptDto>,
    /// Chats whose finished run is being brought in line with the server.
    pub(crate) settling_runs: std::collections::HashSet<String>,
    /// Pictures being uploaded ahead of the prompt that will name them.
    pub(crate) image_uploads: std::collections::HashMap<u64, super::attachments::ImageUpload>,
    /// Contents of the floating card's finished uploads, by server path.
    pub(crate) floating_uploads:
        std::collections::HashMap<String, super::floating_uploads::FloatingUpload>,
    /// A stream burst can contain many provider chunks. The render loop uses
    /// this latch to publish at most one transcript repaint per cadence window.
    pub(crate) stream_render_pending: std::collections::HashMap<String, bool>,
    pub sidebar_visible: bool,
    pub sidebar_width: f32,
    pub right_sidebar_terminals_by_cwd: std::collections::HashMap<String, WorkspaceTerminalState>,
    pub(crate) persisted_bottom_terminals: std::collections::HashMap<String, (usize, usize)>,
    pub(crate) persisted_script_tabs:
        std::collections::HashMap<String, crate::persistence::PersistedScriptTabs>,
    pub project_scripts_by_project:
        std::collections::HashMap<String, super::project_scripts::ProjectScriptsPanelState>,
    pub(crate) project_script_streams:
        std::collections::HashMap<(String, String), (u64, gpui::Task<()>)>,
    pub(crate) project_script_stream_seq: u64,
    /// Active project's shortcut map for window-wide keyboard dispatch. Rebuilt
    /// whenever scripts load or the active project changes. Conflicts (two
    /// scripts in the same project sharing a shortcut) are omitted and surfaced
    /// via `shortcut_conflict` on the row's view model instead.
    pub active_project_shortcuts: std::collections::HashMap<String, String>,
    /// One Devices surface and one Computer surface per server, made when a chat
    /// on that server first opens one, so two desks on two servers never share
    /// a view.
    pub device_views: std::collections::HashMap<String, gpui::Entity<console_ui::DeviceViewer>>,
    pub computer_views: std::collections::HashMap<String, gpui::Entity<console_ui::ComputerViewer>>,
    /// One live agent-browser surface per watched chat, keyed by tab id
    /// (`agentBrowser:<server>:<session>`).
    pub agent_browser_views:
        std::collections::HashMap<String, gpui::Entity<console_ui::AgentBrowserViewer>>,
    /// Active agent browser tab per session, as last reported by the server.
    /// Its presence is what shows the Watch-live pill.
    pub agent_browser_tabs: std::collections::HashMap<String, Vec<console_core::AgentBrowserTab>>,
    pub agent_browser_tabs_fetched_at: std::collections::HashMap<String, std::time::Instant>,
    /// Each chat's floating browser card. A closed one is kept, so it stays
    /// closed for that chat.
    pub agent_browser_previews:
        std::collections::HashMap<String, gpui::Entity<console_ui::AgentBrowserPreview>>,
    /// Ports forwarded from each server, by server id.
    pub forwarded_ports_by_server:
        std::collections::HashMap<String, Rc<[console_core::ForwardedPort]>>,
    pub ports_menu_handle: console_ui::ContextMenuHandle,
    /// In-window menu bar dropdowns (Windows/Linux; macOS uses the native menu).
    pub menubar_file_menu: console_ui::ContextMenuHandle,
    pub menubar_edit_menu: console_ui::ContextMenuHandle,
    /// The pane created by opening a tab in a new split, until its grow-in
    /// animation has been handed to the next render.
    pub(crate) new_split_pane: Option<String>,
    /// Panes zoomed to fill their workspace. Pane ids carry their workspace's
    /// namespace, so each workspace zooms on its own. Never persisted: a
    /// restart always shows the full layout.
    pub(crate) zoomed_panes: std::collections::HashSet<String>,
    /// The `+` dropdown's open state, one per workspace pane.
    pub(crate) new_tab_menus: std::collections::HashMap<String, console_ui::ContextMenuHandle>,
    pub file_tree_nodes: Rc<[console_ui::FileTreeNode]>,
    /// The directory listing request is in flight; the Files tab shows a
    /// spinner until it lands, rather than claiming there are no files.
    pub file_tree_loading: bool,
    /// Generation of the in-flight directory listing. An older fetch landing
    /// late must not clear the spinner for a newer one.
    pub(crate) file_tree_fetch_generation: u64,
    /// Server preview kinds from the filesystem listing, by path. File tabs
    /// opened from links or restored tabs fall back to the local extension map.
    pub file_preview_kinds: std::collections::HashMap<String, String>,
    pub working_changes: Rc<[console_core::types::GitFileEntry]>,
    /// Derived from `working_changes`; only set through
    /// `set_working_changes` so the two cannot disagree.
    pub git_badges: Rc<std::collections::HashMap<String, console_ui::GitBadge>>,
    /// One live fs-watch SSE stream per inspector target: the cwd it watches
    /// plus its task. Dropping the task cancels the stream, so replacing this
    /// on target change is what prevents duplicate stream accumulation.
    pub(crate) file_tree_fs_watch: Option<(String, gpui::Task<()>)>,
    /// Same as `file_tree_fs_watch` for the git-status watch stream.
    pub(crate) file_tree_git_watch: Option<(String, gpui::Task<()>)>,
    /// Live automations and webhook subscriptions fed by SSE streams.
    pub automations_by_server: std::collections::HashMap<String, Vec<console_core::Automation>>,
    pub webhooks_by_server:
        std::collections::HashMap<String, Vec<console_core::WebhookSubscription>>,
    /// Trailing-debounce latch so bursts of fs events fetch the tree once.
    pub(crate) fs_tree_fetch_pending: bool,
    /// The folder being listed now, and whether it was asked for again since.
    pub(crate) file_tree_fetch_inflight: Option<String>,
    pub(crate) file_tree_fetch_queued: bool,
    pub(crate) file_tree_fetched_at: Option<std::time::Instant>,
    /// Folder and content hash of the listing on screen.
    pub(crate) file_tree_signature: Option<(String, u64)>,
    /// The file watch stream is connected right now.
    pub(crate) file_tree_fs_live: bool,
    /// Fetched file list for each open "View all" review tab, keyed by the tab
    /// id (`changesReview:<sessionId>:<commit|worktree>`). Git supplies the rows
    /// (status numstat, or `git show --numstat` for a commit); diffs are fetched
    /// per file on expand, so nothing is carried eagerly.
    pub(crate) changes_review_data:
        std::collections::HashMap<String, Rc<[console_core::types::ChangesRow]>>,
    /// Server-parsed patch per expanded row, keyed by `<tab id>|<path>`. Fetched on
    /// expand rather than with the file list, so opening the tab costs one
    /// request regardless of how many files changed.
    pub(crate) changes_review_diffs: std::collections::HashMap<String, console_core::ParsedDiff>,
    /// Patches whose fetch failed, keyed like `changes_review_diffs`. Without
    /// this a failure is indistinguishable from "still loading", and the row
    /// spins forever waiting for a patch that is never coming.
    pub(crate) changes_review_diff_errors: std::collections::HashSet<String>,
    /// Patches whose fetch is still in flight, keyed like `changes_review_diffs`.
    /// Kept apart from the cache: an in-flight row must stay patchless so the
    /// review row renders its skeleton instead of an empty diff viewer.
    pub(crate) changes_review_diff_loading: std::collections::HashSet<String>,
    /// Commit file lists in flight, so an empty tab reads as loading rather than clean.
    pub(crate) changes_review_rows_loading: std::collections::HashSet<String>,
    /// Commit history per repository, newest page first. Shared by every review
    /// tab reading that checkout.
    pub(crate) changes_review_commits:
        std::collections::HashMap<String, Rc<[console_core::types::GitCommit]>>,
    /// The cursor to resume each repository history from, and whether more
    /// exists. Absent cursor with `has_more` false means the end of history.
    pub(crate) changes_review_more: std::collections::HashMap<String, (Option<String>, bool)>,
    /// Checkouts with a history page in flight. A scroll-driven list asks again
    /// every frame it redraws, so this is what stops the same page being
    /// requested repeatedly.
    pub(crate) changes_review_paging: std::collections::HashSet<String>,
    /// The commit picker's open state and scroll position. One per app: only one
    /// picker can be on screen, and holding it here is what survives the
    /// per-frame rebuild of the review tab.
    pub(crate) changes_review_menu: console_ui::primitives::ContextMenuHandle,
    /// The live history stream, one per watched checkout. Dropping the task
    /// cancels its SSE loop, so switching repository swaps the stream.
    pub(crate) changes_review_commit_watch: Option<(String, gpui::Task<()>)>,
    /// The query the picker is showing results for, applied once typing pauses.
    pub(crate) changes_review_query: String,
    /// Bumped per keystroke so a debounce timer superseded by a later one stays
    /// silent instead of overwriting the newer query.
    pub(crate) changes_review_search_seq: u64,
    /// The commit picker's row list per checkout. Virtualised, and kept across
    /// rebuilds so the scroll position (which decides paging) survives.
    pub(crate) changes_review_commit_list: std::collections::HashMap<String, gpui::ListState>,
    /// What each chat's Changes view is showing: `None` for the working tree,
    /// `Some(sha)` for a commit. Keyed by session, not by tab, so the choice
    /// outlives the tab — closing and reopening it from the palette lands back
    /// on the commit that was picked instead of resetting to the working tree.
    pub(crate) changes_review_selection: std::collections::HashMap<String, Option<String>>,
    /// The live working-tree status per checkout, and the stream feeding it.
    /// Only the working tree has anything to watch; a commit is fixed.
    pub(crate) changes_review_status:
        std::collections::HashMap<String, Rc<[console_core::types::GitFileEntry]>>,
    /// Why a checkout's change list could not be read (not a repository, or a
    /// failed request), keyed like `changes_review_status`. The review tab
    /// shows this instead of claiming the tree is clean.
    pub(crate) changes_review_errors: std::collections::HashMap<String, String>,
    pub(crate) changes_review_status_watch: Option<(String, gpui::Task<()>)>,
    /// A commit's file list, keyed by checkout + sha. Separate from the tab's
    /// rows because the pill needs it with no review tab open.
    pub(crate) changes_review_commit_files:
        std::collections::HashMap<String, Rc<[console_core::types::GitFileEntry]>>,
    /// Paths expanded in a given review tab (local UI state, not persisted).
    /// Every file starts collapsed by default.
    pub(crate) changes_review_expanded:
        std::collections::HashMap<String, std::collections::HashSet<String>>,
    /// Tree contents and expanded folders for each open Files tab, keyed by tab id.
    pub(crate) file_tree_data: std::collections::HashMap<String, Rc<[console_ui::FileTreeNode]>>,
    pub(crate) file_tree_expanded:
        std::collections::HashMap<String, std::collections::HashSet<String>>,
    pub(crate) file_tree_scrolls: std::collections::HashMap<String, gpui::ScrollHandle>,
    pub file_tree_selected_path: Option<String>,
    /// One-shot path to scroll into view in the Files tree.
    pub file_tree_reveal_path: Option<String>,
    pub session_subagents:
        std::collections::HashMap<String, Rc<[console_core::types::SubagentInfo]>>,
    /// Pull requests linked to each session, used by the composer PR chips.
    pub session_pull_requests:
        std::collections::HashMap<String, Rc<[console_core::types::LinkedPullRequest]>>,
    /// When each session's chip row was last fetched, for the staleness
    /// refresh: a missed bus event must not leave a chip wrong forever.
    pub(crate) session_pull_requests_fetched_at:
        std::collections::HashMap<String, std::time::Instant>,
    /// Sessions with a chip fetch in flight, so repeated triggers collapse
    /// into one request instead of one per render frame.
    pub(crate) session_pull_requests_loading: std::collections::HashSet<String>,
    /// Background work per session id (detached shells, subagents), fed by the
    /// run stream and hydrated from the work list endpoint.
    pub session_background_work:
        std::collections::HashMap<String, Rc<[console_core::BackgroundWork]>>,
    pub open_file_contents: std::collections::HashMap<String, String>,
    /// Bumped per path whenever its content is stored, so a view built from
    /// it can tell it is current without rereading the content every frame.
    pub open_file_versions: std::collections::HashMap<String, u64>,
    pub open_file_version_counter: u64,
    /// Why a file tab could not load, by path. A path in here is not asked
    /// for again until the tab is reopened, so a missing file shows its error
    /// instead of re-requesting every frame.
    pub open_file_errors: std::collections::HashMap<String, String>,
    pub open_image_contents: std::collections::HashMap<String, ImageFileState>,
    /// Media metadata for video/audio/PDF/details file tabs, probed via the
    /// media endpoint (or the parent listing for details). Keyed by path.
    pub open_media_contents: std::collections::HashMap<String, FileMediaDetails>,
    /// Live webview surfaces for media file tabs, keyed by path.
    pub file_media_views:
        std::collections::HashMap<String, gpui::Entity<console_ui::FileMediaView>>,
    pub svg_preview_mode: std::collections::HashMap<String, console_ui::SvgViewMode>,
    pub open_diff_contents: std::collections::HashMap<String, console_core::DiffResult>,
    pub viewer_list_states: std::collections::HashMap<String, ListState>,
    pub viewer_scrollbar_states:
        std::collections::HashMap<String, std::rc::Rc<console_ui::ScrollbarState>>,
    pub viewer_editor_views: std::collections::HashMap<
        String,
        (
            usize,
            u64,
            gpui::Entity<editor_ui::EditorState>,
            gpui::Entity<editor_ui::EditorView>,
        ),
    >,
    pub viewer_editor_subscriptions: std::collections::HashMap<String, Vec<gpui::Subscription>>,
    /// Last observed dirty flag per open file, so the editor observer only
    /// repaints the app when the flag actually flips rather than on every
    /// keystroke.
    pub(crate) dirty_file_paths_cache: std::collections::HashMap<String, bool>,
    /// The ETag each open file's content was loaded at. Sent as `base_etag`
    /// on save so the server refuses a buffer that went stale behind us.
    /// Kept unchanged while a dirty buffer survives an external content change
    /// precisely so that save is caught.
    pub viewer_file_etags: std::collections::HashMap<String, String>,
    /// Editor saves waiting on the API, consumed by the host task. The save
    /// handler is synchronous, so it only enqueues and reports `Deferred`.
    pub(crate) file_save_tx: tokio::sync::mpsc::UnboundedSender<FileSaveRequest>,
    /// Set while a save for that path is in flight, so two quick cmd-s presses
    /// land at the server in order and the later one reuses the etag the
    /// earlier one returned.
    pub(crate) file_saves_in_flight: std::collections::HashSet<String>,
    /// Paths with a save queued behind the in-flight one, so a burst of cmd-s
    /// collapses into one follow-up save rather than an unbounded queue.
    pub(crate) file_saves_pending: std::collections::HashSet<String>,
    /// Paths whose tab is waiting on a save before closing. The close is
    /// retried from `finish_file_save`, so a dirty tab's X cannot outrun the
    /// write it asked for.
    pub(crate) file_closes_awaiting_save: std::collections::HashMap<String, (String, String)>,
    /// Pending 1-based target line to select/scroll to when a file's EditorView is created/rendered.
    pub pending_file_line: std::collections::HashMap<String, u32>,

    /// Comment-gutter selections from editor views. The editor reports through
    /// a plain callback (no app context), so handlers push here and a spawned
    /// task opens the card on the app's behalf.
    pub(crate) file_comment_tx: tokio::sync::mpsc::UnboundedSender<FileCommentRequest>,
    pub viewer_diff_views: std::collections::HashMap<
        String,
        (
            usize,
            u64,
            gpui::Entity<editor_ui::DiffState>,
            gpui::Entity<editor_ui::DiffView>,
        ),
    >,
    pub viewer_cached_markdown_views: std::collections::HashMap<
        String,
        (
            u64,
            std::rc::Rc<std::cell::RefCell<console_ui::MarkdownView>>,
        ),
    >,
    pub viewer_markdown_selections:
        std::collections::HashMap<String, console_ui::markdown::render::TranscriptSelection>,
    /// Retained virtualization state for the sidebar session history.
    pub sidebar_list_state: ListState,
    /// Live drag-resize anchor, owned by `layout`.
    pub(crate) sidebar_resize_start: Option<(f32, f32)>,
    /// Active split divider drag: (split_id, direction, start_pos, start_sizes, extent_px)
    pub(crate) split_resize: Option<(
        String,
        console_core::SplitDirection,
        gpui::Point<gpui::Pixels>,
        [f32; 2],
        f32,
    )>,
    pub sidebar_sections: super::SidebarSections,
    /// Last window frame known to be on disk. Seeded from storage at startup
    /// and compared in memory each render, so unchanged frames perform no I/O.
    pub(crate) saved_window_state: Option<persistence::window::PersistedWindowState>,
    /// Window frame captured since the last flush, waiting out the persist
    /// debounce. While a drag continuously changes bounds this holds the
    /// newest frame and a single trailing timer writes it.
    pub(crate) pending_window_state: Option<persistence::window::PersistedWindowState>,
    /// Last render-loop window-bounds poll. Keeps the per-frame
    /// `maybe_persist_window_state` check to an `Instant` comparison so idle
    /// renders skip the `window.window_bounds()` OS call.
    pub(crate) last_window_poll: Option<std::time::Instant>,
    /// ⌘K-style command palette (New Chat, New Terminal, …).
    pub command_palette: Entity<CommandPalette>,
    /// ⌘⇧P palette for switching between open chat and terminal tabs.
    pub tab_palette: Entity<CommandPalette>,
    /// ⌘P quick file open palette, scoped to the active pane's project root.
    pub quick_open_palette: Entity<QuickOpenPalette>,
    /// ⌘⇧F global content search panel, scoped to the active pane's project root.
    pub global_search_panel: Entity<GlobalSearchPanel>,
    /// ⌘O remote directory browser / project picker.
    pub project_browse_palette: Entity<ProjectBrowsePalette>,
    /// ⌘N launcher card: describe a task, pick project/branch/model/thinking,
    /// and spin up the session that runs it. Plain state, not an `Entity` — the
    /// app builds its element during its own render.
    pub floating_composer: FloatingComposerState,
    /// True while `restore_floating_choices` is running: the server change it
    /// drives must not stash the half-restored state.
    pub(crate) floating_restoring: bool,
    /// Live terminal surfaces keyed by terminal id. Tabs reference these via
    /// `WorkspaceTabConfig::Terminal { terminal_id }`.
    pub terminals: std::collections::HashMap<String, Entity<TerminalView>>,
    /// Live browser surfaces keyed by browser id. Tabs reference these via
    /// `WorkspaceTabConfig::Browser { browser_id }`. Separate from the
    /// inspector's singleton `browser_view`.
    pub browser_views: std::collections::HashMap<String, Entity<console_ui::BrowserView>>,
    /// Resolved serve URLs for artifact tabs, keyed by tab id. The tab config
    /// carries no url; the resolve is async, so it is cached here for
    /// rehydrated tabs to reuse after a restart.
    pub artifact_urls: std::collections::HashMap<String, String>,
    /// Provider sign-in state for the Providers page. See state/auth.rs.
    pub auth: Entity<super::auth::ProviderAuthSettings>,
    /// GitHub git-credential state for the Providers page. Separate from
    /// `auth_status` because GitHub authenticates by pasted token rather than
    /// OAuth — see state/github.rs.
    pub github: Entity<super::github::GithubSettings>,
    /// The connected GitHub account's repositories for the project menu's
    /// GitHub section. None until the first fetch; a failed fetch surfaces
    /// `github_repos_error` instead, so "none" never means "unreachable".
    pub github_repos: Option<std::rc::Rc<[console_core::types::GithubRepo]>>,
    /// True while the repo list is being fetched.
    pub github_repos_loading: bool,
    /// Failure text for the repo list and repo-task actions, shown verbatim
    /// in the menu's GitHub section. Cleared on any retry.
    pub github_repos_error: Option<String>,
    /// Whether a repo-list fetch has completed at least once for the active
    /// server. The project menus fetch on open until this is true, so the
    /// list is ready by the second open without a boot-time request that
    /// would race the environment's base URL.
    pub github_repos_loaded: bool,
    /// Bumped to make an in-flight paged fetch drop its remaining pages.
    pub github_repos_generation: u64,
    /// The status line of the clone a repo task (clone + open or clone +
    /// select) is waiting on, like "Cloning console… 45%". The footer chip and
    /// the floating card show it, and a second tap waits instead of firing a
    /// duplicate clone.
    pub repo_task_cloning: Option<String>,
    /// Pasted provider API keys. See state/provider_credentials.rs.
    pub provider_credentials: Entity<super::provider_credentials::ProviderCredentialSettings>,
    /// Speech-to-text account state. Separate from provider credentials
    /// because these keys are stored server-side for transcription, not chat.
    /// See state/stt.rs.
    pub stt: Entity<super::stt::SttSettings>,
    /// The live microphone capture. `Some` while recording; the stream keeps
    /// running until `stop_speech_recording` takes it.
    pub stt_recorder: Option<crate::recording::Recorder>,
    /// The pane the take will be dictated into when it is transcribed.
    pub stt_recording_pane: Option<String>,
    /// The chat that pane showed when the take started. The transcript belongs
    /// to it even if the pane has moved on.
    pub stt_recording_session: Option<String>,
    /// When the current take started, for the elapsed-time display.
    pub stt_recording_started_at: Option<std::time::Instant>,
    /// Elapsed seconds of the current take, ticked by a spawn loop so the
    /// composer can repaint the `0:07` label.
    pub stt_recording_secs: u32,
    /// Rolling mic levels (0..1, newest last) sampled while a take runs, for
    /// the composer's live waveform. Kept after stop so the transcribing
    /// state can show it frozen; cleared once transcription settles.
    pub stt_waveform: Rc<[f32]>,
    /// Smoothed current level, so neighbours in the waveform ramp instead
    /// of jumping between raw peaks (≈18 samples a second).
    pub stt_waveform_level: f32,
    /// True while a finished take is being transcribed.
    pub stt_transcribing: bool,
    /// Failure text for the recording flow, shown by the composer. Auto-
    /// dismisses after a few seconds like other banners (see state/errors.rs);
    /// the generation guards against a stale timer clearing a newer error.
    pub stt_mic_error: Option<String>,
    pub stt_mic_error_generation: u64,
    /// The Console account: sign-in, server list and approvals. See
    /// state/account.rs.
    pub account: Entity<super::account::AccountState>,
    pub login_inputs: super::account::LoginInputs,
    /// Binary integration rows for the Integrations page. See
    /// state/integrations.rs.
    pub integrations: Entity<super::integrations::IntegrationSettings>,
    pub usage_reports:
        Option<Rc<std::collections::HashMap<String, Option<console_core::types::UsageReport>>>>,
    pub usage_loading: bool,
    /// Usage tab sub-view: false = provider limits, true = token stats.
    pub usage_show_stats: bool,
    pub usage_stats: Option<Rc<console_core::types::UsageStats>>,
    pub usage_stats_days: i32,
    pub usage_stats_loading: bool,
    pub usage_last_fetched: Option<std::time::SystemTime>,
    /// Estimated context-window occupancy per session id, fed by the
    /// `contextUpdate` stream frames and the on-demand context endpoint.
    pub context_usage: std::collections::HashMap<String, console_core::types::ContextSnapshot>,
    pub environments: Vec<super::environments::Environment>,
    pub env_probes: std::collections::HashMap<String, console_ui::settings::ProbeState>,
    pub sessions_by_env: std::collections::HashMap<String, Rc<[SessionListItem]>>,
    pub projects_by_env: std::collections::HashMap<String, Rc<[ProjectInfo]>>,
    pub sidebar_env_filter: Option<String>,
    /// Projects the sidebar is filtered to; empty means all. `NO_PROJECT_KEY` stands for chats with no project.
    pub sidebar_project_filter: std::collections::HashSet<String>,
    pub(crate) sidebar_filter_search: Entity<ComposerInput>,
    /// The server a settings page or a new chat starts on. A starting value the
    /// user can change in the page, never a mode: it gates nothing.
    pub selected_server_id: Option<String>,
    /// The server of the chat opened last, remembered for the starting rule.
    pub last_chat_server_id: Option<String>,
    /// The server picked on the pull requests page, remembered between launches.
    pub pull_requests_server_id: Option<String>,
    /// The filters of the pull requests page, remembered between launches.
    pub pull_requests_filters: Option<console_ui::PullRequestFilters>,
    /// The project the last new chat was launched in, remembered between launches.
    pub last_chat_project_id: Option<String>,
    /// One server-wide event stream per server, keyed like the notification
    /// streams. Its cursor lives in `bus_cursors`.
    pub(crate) bus_streams: std::collections::HashMap<String, (String, gpui::Task<()>)>,
    /// Last sequence applied per server; a reconnect resumes from it.
    pub(crate) bus_cursors: std::collections::HashMap<String, i64>,
    /// Highest applied version per (server, entity, id), so replayed or older
    /// events are ignored.
    pub(crate) bus_versions: std::collections::HashMap<(String, String, String), i64>,
    /// Which server a chat belongs to, for chats no list holds yet: restored
    /// desks, notification banners, and chats whose server has not answered.
    /// Persisted, because a restart restores the workspace before any server
    /// has said anything.
    pub session_env_hint: std::collections::HashMap<String, String>,
    /// Servers whose chat list has answered at least once this run. The dead
    /// workspace sweep and the scroll-position prune read every server's list,
    /// so they must wait until every saved server has had its say.
    pub(crate) answered_servers: std::collections::HashSet<String>,
    /// Servers holding more chats than their list shows. A chat missing from
    /// one of these lists is not gone.
    pub(crate) partial_session_lists: std::collections::HashSet<String>,
    /// Chats whose pane is waiting for an owner: a restored or linked chat whose
    /// server has not listed it yet. Keyed by (pane id, chat id) so the load
    /// resumes into the pane that asked for it.
    pub(crate) pending_chat_loads: std::collections::HashSet<(String, String)>,
    /// Chats already retried once after a failed load, so a chat that keeps
    /// failing is not refetched on every list refresh.
    pub(crate) chat_load_retried: std::collections::HashSet<String>,
    /// Servers whose chat list is being fetched now, and those asked again while
    /// it was: a burst of events from one server costs one request and one more,
    /// not one each.
    pub(crate) session_reload_inflight: std::collections::HashSet<String>,
    pub(crate) session_reload_queued: std::collections::HashSet<String>,
    /// Servers whose chat list failed to load and is about to be tried again.
    pub(crate) session_reload_retry: std::collections::HashSet<String>,
    /// Header fetches under way, by (server, chat); true when the chat changed
    /// again since the request left.
    pub(crate) session_header_refresh: std::collections::HashMap<(String, String), bool>,
    /// Servers seen to send a chat's header along with its bus events.
    pub(crate) bus_header_servers: std::collections::HashSet<String>,
    /// Servers whose lists or model catalog changed since they were last saved to disk.
    pub(crate) list_save_pending: std::collections::HashSet<String>,
    /// The server the first screen reads from, until its first list lands.
    pub(crate) boot_server_id: Option<String>,
    /// A chat this window was opened for, until some list names it.
    pub(crate) open_when_listed: Option<String>,
    /// Open chats whose transcript is being refreshed from a bus event, and
    /// those asked again while it was: a burst of messages costs one request.
    pub(crate) transcript_refresh_inflight: std::collections::HashSet<String>,
    pub(crate) transcript_refresh_queued: std::collections::HashSet<String>,
    /// Chats whose refresh failed, tried again when their server is back.
    pub(crate) transcript_refresh_missed: std::collections::HashSet<String>,
    /// Open chats whose file changes are being refetched from a bus event,
    /// and those asked again while it was: a burst of writes costs one request.
    pub(crate) file_changes_refresh_inflight: std::collections::HashSet<String>,
    pub(crate) file_changes_refresh_queued: std::collections::HashSet<String>,
    pub sidebar_filter_menu: console_ui::primitives::ContextMenuHandle,
    pub settings_server_menu: console_ui::primitives::ContextMenuHandle,
    /// Saved layouts keyed by (server id, chat id): two servers can hold a chat
    /// with the same id.
    pub session_layouts_cache:
        std::collections::HashMap<(String, String), crate::persistence::PersistedWorkspace>,
    pub deleted_sessions: Vec<SessionListItem>,
    /// A restore or delete of the whole trash is running on the server.
    pub emptying_trash: bool,
    /// Why the last restore or delete in the trash failed.
    pub trash_error: Option<String>,
    /// The settings view. One per window, reused across openings, so a
    /// half-filled form keeps what was typed into it.
    pub settings_view: Option<gpui::Entity<crate::settings_window::SettingsWindow>>,
    /// True while the settings are taking over the window.
    ///
    /// The settings replace the whole window — sidebar, tabs, chat and
    /// inspector — rather than sitting in a tab beside a conversation: a
    /// settings page is not something you read next to a chat.
    pub settings_open: bool,
    /// The pull requests page. Created on first open and kept, so the filters
    /// and the open pull request survive switching back to a chat.
    pub(crate) pull_requests_view: Option<gpui::Entity<console_ui::PullRequestsView>>,
    /// Per-tab PR detail views, keyed by the workspace tab id.
    pub(crate) pull_request_views:
        std::collections::HashMap<String, gpui::Entity<console_ui::PullRequestsView>>,
    /// True while the page replaces the workspace. The sidebar stays.
    pub(crate) pull_requests_open: bool,
    /// New Project dialog window (File ▸ New Project…). Tracked like the
    /// settings window so a second menu click focuses the open dialog instead
    /// of stacking copies.
    pub new_project_dialog_handle: Option<gpui::AnyWindowHandle>,
    /// Folder-chooser window opened from the New Project dialog's "Choose
    /// folder…" button. A separate window rather than an overlay on purpose:
    /// an overlay owned by the dialog window can surface BEHIND it, and one
    /// built during render is rebuilt every frame so it never appears at all.
    pub file_browser_window_handle: Option<gpui::AnyWindowHandle>,
    /// New Project dialog, so the folder chooser can report the chosen path
    /// back without holding a window handle of its own.
    pub new_project_dialog_view:
        Option<gpui::WeakEntity<crate::new_project_dialog::NewProjectDialog>>,
    pub main_window_handle: Option<gpui::AnyWindowHandle>,
    /// True only for windows launched as the persisted main window.
    /// Secondary "New Window" windows never persist layout or bounds.
    pub is_main_window: bool,
    /// Chrome import state for the Browser settings tab. See
    /// state/chrome_import.rs.
    pub chrome: Entity<super::chrome_import::ChromeImportSettings>,
    pub update: Entity<super::updates::UpdateSettings>,
    pub drafts: std::collections::HashMap<String, InMemoryDraft>,
    /// Session IDs whose draft is confirmed for sidebar display.
    /// Only updated when a tab closes (or submit). Typing never touches this —
    /// so the sidebar stays frozen while a tab is open.
    pub sidebar_draft_ids: std::collections::HashSet<String>,
    pub is_window_active: bool,
    /// When this window last lost focus, so a long absence can restart streams.
    /// Wall clock: `Instant` stands still while a Mac sleeps.
    pub(crate) last_inactive: Option<std::time::SystemTime>,
    pub _subscriptions: Vec<Subscription>,
}

pub(crate) fn rc_slice_edit<T: Clone>(rc: &mut Rc<[T]>, f: impl FnOnce(&mut Vec<T>)) {
    let mut vec = rc.to_vec();
    f(&mut vec);
    *rc = Rc::from(vec);
}

pub(crate) fn rc_slice_update<T: Clone, R>(rc: &mut Rc<[T]>, f: impl FnOnce(&mut [T]) -> R) -> R {
    if let Some(slice) = Rc::get_mut(rc) {
        f(slice)
    } else {
        let mut vec = rc.to_vec();
        let res = f(&mut vec);
        *rc = Rc::from(vec);
        res
    }
}
