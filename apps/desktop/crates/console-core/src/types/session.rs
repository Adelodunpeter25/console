/// Optional pagination parameters for [`crate::services::SessionService::get`].
///
/// The server returns at most `limit` messages per response. With `before`
/// set to a rowid from a previous response's `next_cursor`, only messages
/// strictly older than that row are returned.
#[derive(Clone, Copy, Debug, Default)]
pub struct SessionPageOptions {
    pub limit: Option<u32>,
    pub before: Option<i64>,
}

use super::agent::{ImageAttachment, QueuedPrompt};
use super::chat::Turn;
use super::events::BackgroundWork;
use super::model::ThinkingLevel;
use serde::{Deserialize, Serialize};

// Canonical wire type from the shared protobuf schema
// (proto/console/v1/session.proto). Timestamps encode as protojson strings;
// status and thinking level stay plain strings, matched literally.
pub use console_proto::{SessionHeader, SessionListItem, SessionWorktree};

pub fn session_list_item_from_header(h: &SessionHeader) -> SessionListItem {
    SessionListItem {
        id: h.id.clone(),
        title: h.title.clone(),
        cwd: h.cwd.clone(),
        project_id: h.project_id.clone(),
        created_at: h.created_at,
        updated_at: h.updated_at,
        status: h.status.clone(),
        deleted_at: h.deleted_at,
        worktree: h.worktree.clone(),
        r#box: h.r#box.clone(),
        pinned_at: h.pinned_at,
        settled_at: h.settled_at,
        snoozed_until: h.snoozed_until,
        unread: h.unread,
        launch_state: h.launch_state.clone(),
        launch_kind: h.launch_kind.clone(),
        title_pending: h.title_pending,
        row_status: h.row_status.clone(),
        read_action: h.read_action.clone(),
        slug: h.slug.clone(),
        provider: h.provider.clone(),
    }
}

// Run statuses were a snake_case enum; the wire is strings now. UI-domain
// construction/comparison moved to plain strings with the server vocabulary
// (idle/working/done/needs_attention); unknown values fall through to the
// default branches at each match site.
pub trait SessionHeaderExt {
    fn display_title(&self) -> &str;

    fn sort_timestamp(&self) -> i64;

    fn is_pinned(&self) -> bool;
}

impl SessionHeaderExt for SessionHeader {
    fn display_title(&self) -> &str {
        // The server guarantees a non-empty stored title (Create/UpdateTitle
        // default it), so there is no client-side fallback to keep in sync.
        let trimmed = self.title.trim();
        if let Some(first_line) = trimmed.lines().find(|l| !l.trim().is_empty()) {
            first_line.trim()
        } else {
            trimmed
        }
    }

    fn sort_timestamp(&self) -> i64 {
        self.updated_at.max(self.created_at)
    }

    fn is_pinned(&self) -> bool {
        self.pinned_at.is_some()
    }
}

impl SessionHeaderExt for SessionListItem {
    fn display_title(&self) -> &str {
        let trimmed = self.title.trim();
        if let Some(first_line) = trimmed.lines().find(|l| !l.trim().is_empty()) {
            first_line.trim()
        } else {
            trimmed
        }
    }

    fn sort_timestamp(&self) -> i64 {
        self.updated_at.max(self.created_at)
    }

    fn is_pinned(&self) -> bool {
        self.pinned_at.is_some()
    }
}
/// One user prompt from `GET /api/sessions/:id/prompts`. `id` matches the
/// message id on loaded transcript messages.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPrompt {
    pub id: String,
    pub created_at: i64,
    pub preview: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetailResponse {
    #[serde(alias = "session")]
    pub header: SessionHeader,
    /// Server-assembled turns, oldest first.
    #[serde(default, skip_serializing, deserialize_with = "deserialize_turns")]
    pub turns: Vec<Turn>,
    /// Whether older turns exist before the oldest turn in `turns`.
    #[serde(default)]
    pub has_more: bool,
    /// Rowid cursor for the next older batch; null when at the start of history.
    #[serde(default)]
    pub next_cursor: Option<i64>,
}

fn deserialize_turns<'de, D>(deserializer: D) -> Result<Vec<Turn>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw: Vec<serde_json::Value> = serde::Deserialize::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|value| serde_json::from_value::<console_proto::TranscriptTurn>(value).ok())
        .map(Turn::from_proto)
        .collect())
}

pub use console_proto::FileChangeSummary;

/// Everything a pane needs to paint a freshly opened chat in one round-trip.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionBootstrapResponse {
    #[serde(flatten)]
    pub detail: SessionDetailResponse,
    pub changes: Vec<SessionFileChange>,
    /// Whole-session totals computed by the server; absent on older servers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_change_summary: Option<FileChangeSummary>,
    pub suggestions: Vec<String>,
    pub queued_prompts: Vec<QueuedPrompt>,
    pub background_work: Vec<BackgroundWork>,
    pub draft: Option<console_proto::ChatDraft>,
    #[serde(default)]
    pub pending_questions: Vec<console_proto::AskQuestionRequest>,
    /// `changes` covers only the turns on this page.
    #[serde(default)]
    pub changes_partial: bool,
}

impl SessionDetailResponse {
    /// Convert a binary history page. The JSON path uses the same field
    /// names, so callers see one type either way.
    pub fn from_proto_page(p: console_proto::SessionMessagesPage) -> Self {
        Self {
            header: p.header.unwrap_or_default(),
            turns: p.turns.into_iter().map(Turn::from_proto).collect(),
            has_more: p.has_more,
            next_cursor: p.next_cursor,
        }
    }
}

impl SessionBootstrapResponse {
    /// Convert the binary envelope. Messages are the only field needing a
    /// hand-written decoder; the rest are generated proto types already
    /// used by the JSON path.
    pub fn from_proto(p: console_proto::SessionBootstrapResponse) -> Self {
        Self {
            detail: SessionDetailResponse {
                header: p.header.unwrap_or_default(),
                turns: p.turns.into_iter().map(Turn::from_proto).collect(),
                has_more: p.has_more,
                next_cursor: p.next_cursor,
            },
            changes: p.changes,
            file_change_summary: p.file_change_summary,
            suggestions: p.suggestions,
            queued_prompts: p.queued_prompts,
            background_work: p
                .background_work
                .into_iter()
                .map(BackgroundWork::from_proto)
                .collect(),
            draft: p.draft,
            pending_questions: p.pending_questions,
            changes_partial: p.changes_partial,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSessionDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<ThinkingLevel>,
    /// Opt into a fresh worktree + branch backing the new session. An empty
    /// spec (all fields None) lets the server auto-derive the branch name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<CreateWorktreeSpec>,
    /// Opt into a private copy of `cwd`. Mutually exclusive with `worktree`.
    #[serde(default, rename = "box", skip_serializing_if = "std::ops::Not::not")]
    pub r#box: bool,
}

/// Client-facing worktree request for `POST /api/sessions`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateWorktreeSpec {
    /// Names the branch to create. Omitted means the server derives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// An existing branch to cut the new branch from. Distinct from `branch`
    /// because an existing branch's name can never be reused as the new
    /// branch's name — git rejects `worktree add -b <existing>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
}

/// Request body for `POST /api/sessions/with-worktree` — the instant launch:
/// the server creates the session immediately and provisions the worktree +
/// runs `prompt` in the background. The response header carries
/// launchState ("provisioning" / "failed") until the prompt is running.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchWorktreeDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<ThinkingLevel>,
    pub worktree: CreateWorktreeSpec,
    pub prompt: LaunchPromptDto,
}

/// Request body for `POST /api/sessions/with-box` — the instant box launch:
/// the server creates the session immediately, copies `cwd` into a private
/// folder and runs `prompt` in the background. No worktree key is sent: the
/// two checkout kinds are mutually exclusive.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchBoxDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<ThinkingLevel>,
    pub prompt: LaunchPromptDto,
}

/// The first prompt of a chat launched together with it. For a worktree or box
/// launch the server stores it and runs it once the checkout exists.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPromptDto {
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<ImageAttachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<ThinkingLevel>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSessionDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    // Double option: None omits the key (server infers from cwd),
    // Some(None) sends explicit null (server takes the scratchpad path),
    // Some(Some(id)) links the project. `No project` must send null —
    // omitting the key would let the server re-infer the old project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<ThinkingLevel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
}

/// Request body for `POST /api/sessions/:id/fork` — the message to fork
/// through (inclusive). Hand-built like the other session POST bodies.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkSessionDto {
    pub message_id: String,
}

/// Canonical wire type from the shared protobuf schema
/// (proto/console/v1/session.proto). Counts narrow to u32 and stay JSON
/// numbers; updated_at encodes as a protojson string.
pub use console_proto::{ParsedDiff, SessionFileChange, SessionFileChangeDiff};
