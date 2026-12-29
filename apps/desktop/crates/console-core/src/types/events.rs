use super::agent::{ImageAttachment, ProtoAgentUserMessage, QueuedPrompt};
use super::model::ThinkingLevel;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunPromptDto {
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_files: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<ThinkingLevel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<ImageAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<Vec<crate::types::agent::BrowserElementAnnotation>>,
    /// Names this prompt across resends, so a server that already took it
    /// answers with the same run instead of starting a second one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_message_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerQuestionDto {
    pub request_id: String,
    pub answer: serde_json::Value,
}

/// Body of `POST /api/sessions/:id/pastes`: one collapsed large paste.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePasteDto {
    pub text: String,
}

/// Server-side response: the file stored for the paste. `path` becomes the
/// mention the composer inserts; `name` is the chip tooltip.
/// Server-side response: the file stored for a generic composer upload.
/// `path` becomes the mention the composer inserts; `name` is the chip label.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadResult {
    pub name: String,
    pub path: String,
    pub size: usize,
}

/// Server-side response for one chunked-upload round trip. `path` is set only
/// on the final chunk, when the received bytes reach the declared total.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadChunkResult {
    pub upload_id: String,
    pub received: i64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub size: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteResult {
    pub name: String,
    pub path: String,
    pub lines: usize,
    pub bytes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundWork {
    pub id: String,
    pub session_id: String,
    #[serde(default)]
    pub parent_run_id: Option<String>,
    #[serde(default)]
    pub parent_call_id: Option<String>,
    pub kind: String,
    pub status: String,
    pub created_at: String,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub finished_at: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub metadata: HashMap<String, String>,
}

impl BackgroundWork {
    /// Decode the proto row served by the binary session bootstrap.
    pub fn from_proto(p: console_proto::BackgroundWork) -> Self {
        Self {
            id: p.id,
            session_id: p.session_id,
            parent_run_id: p.parent_run_id,
            parent_call_id: p.parent_call_id,
            kind: p.kind,
            status: p.status,
            created_at: p.created_at,
            started_at: p.started_at,
            finished_at: p.finished_at,
            summary: p.summary,
            error: p.error,
            metadata: p.metadata,
        }
    }

    /// A detached shell that is still running: what the chat banner and the
    pub fn is_running_shell(&self) -> bool {
        self.kind == "shell" && self.status == "running"
    }

    /// The command line to show for a shell: its first command line, else the
    /// summary, else a short id.
    pub fn shell_command(&self) -> String {
        let first = |s: &str| s.lines().next().unwrap_or("").trim().to_string();
        self.metadata
            .get("command")
            .map(|c| first(c))
            .filter(|c| !c.is_empty())
            .or_else(|| self.summary.as_deref().map(first).filter(|c| !c.is_empty()))
            .unwrap_or_else(|| format!("Shell {}", self.id.chars().take(6).collect::<String>()))
    }
}

/// Paged output for a detached shell
/// (`GET /api/sessions/:id/background-work/:workId/output`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundWorkOutput {
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
    #[serde(default)]
    pub next_cursor: i64,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub timed_out: bool,
}

/// One pushed frame of a shell's live output
/// (`.../background-work/:workId/output/stream`). `stdout` is only what is new
/// since the previous frame; `stderr` is present only when it changed.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundWorkOutputFrame {
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: Option<String>,
    #[serde(default)]
    pub next_cursor: i64,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub timed_out: bool,
}

impl BackgroundWorkOutput {
    pub fn is_running(&self) -> bool {
        self.status == "running"
    }

    /// Fold one pushed frame into the accumulated output: new stdout is
    /// appended, stderr is replaced when the frame carries it, and the status
    /// fields always take the frame's values.
    pub fn apply_frame(&mut self, frame: BackgroundWorkOutputFrame) {
        self.stdout.push_str(&frame.stdout);
        if let Some(stderr) = frame.stderr {
            self.stderr = stderr;
        }
        self.next_cursor = frame.next_cursor;
        self.truncated |= frame.truncated;
        self.status = frame.status;
        self.exit_code = frame.exit_code;
        self.timed_out = frame.timed_out;
    }

    /// stdout followed by stderr, as one block of text.
    pub fn combined(&self) -> String {
        let mut out = self.stdout.clone();
        if !self.stderr.trim().is_empty() {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&self.stderr);
        }
        out
    }

    /// Status line: Running, Exited · code 0, Stopped, Timed out, ...
    pub fn status_label(&self) -> String {
        let code = self
            .exit_code
            .map(|c| format!(" · code {c}"))
            .unwrap_or_default();
        if self.timed_out {
            "Timed out".into()
        } else {
            match self.status.as_str() {
                "running" => "Running".into(),
                "killed" => "Stopped".into(),
                "exited" => format!("Exited{code}"),
                "failed" => format!("Failed{code}"),
                other => other.to_string(),
            }
        }
    }
}

/// The largest tool result body the server sends whole on the run stream.
pub const LIVE_RESULT_PREVIEW_BYTES: u64 = 4096;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AgentSessionEvent {
    SessionStart {
        #[serde(default, rename = "startedAt")]
        started_at: Option<String>,
        #[serde(default, rename = "elapsedMs")]
        elapsed_ms: Option<i64>,
    },
    TurnStart {
        prompt: String,
        #[serde(default)]
        source: Option<String>,
        #[serde(default, rename = "sourceProvider")]
        source_provider: Option<String>,
        /// Full user message (attachments, annotations, context files,
        /// approval mode) so turns this client did not send locally —
        /// drained queued prompts, steers, replays — paint completely.
        /// Absent on synthetic wake turns.
        #[serde(default, rename = "userMessage")]
        user_message: Option<ProtoAgentUserMessage>,
        /// The id the user message is stored under, so the painted bubble
        /// can be stamped with it and per-turn records keyed by it attach.
        #[serde(default, rename = "userMessageId")]
        user_message_id: Option<String>,
    },
    ModelStreamStart {
        #[serde(rename = "turnId")]
        turn_id: String,
    },
    ModelStreamPart {
        part: console_proto::ModelStreamPart,
    },
    ModelStreamEnd {
        #[serde(rename = "turnId")]
        turn_id: String,
        #[serde(default)]
        turn: Option<console_proto::AgentAssistantMessage>,
        /// The turn's text was left blank because it was already streamed;
        /// [`crate::utils::step_text::StepText`] puts it back.
        #[serde(default, rename = "textStreamed")]
        text_streamed: bool,
    },
    ToolExecutionStart {
        calls: Vec<console_proto::ToolCall>,
    },
    AskQuestion {
        request: console_proto::AskQuestionRequest,
    },
    QuestionResolved {
        #[serde(default, rename = "requestId", alias = "request_id")]
        request_id: String,
    },
    ToolExecutionResult {
        result: console_proto::ToolResult,
        /// Message that will hold the full body once the tool phase is saved.
        #[serde(default, rename = "resultMessageId")]
        result_message_id: Option<String>,
        /// Bytes in the full body; over [`LIVE_RESULT_PREVIEW_BYTES`] the
        /// result carries only a preview of its start.
        #[serde(default, rename = "resultSize")]
        result_size: Option<u64>,
    },
    ToolExecutionEnd {
        #[serde(default)]
        results: Vec<console_proto::ToolResult>,
    },
    /// The gap since the last frame this client saw cannot be replayed: the
    /// transcript has to be fetched again.
    StreamReset,
    Compaction {
        summary: String,
        #[serde(rename = "originalMessageCount")]
        original_message_count: usize,
    },
    TurnEnd {
        #[serde(rename = "turnId")]
        turn_id: String,
    },
    SubagentStart {
        #[serde(flatten)]
        event: console_proto::SubagentStartEvent,
    },
    SubagentActivity {
        #[serde(flatten)]
        event: console_proto::SubagentActivityEvent,
    },
    SubagentEnd {
        #[serde(flatten)]
        event: console_proto::SubagentEndEvent,
    },
    BackgroundWorkStarted {
        work: BackgroundWork,
    },
    BackgroundWorkProgress {
        work: BackgroundWork,
    },
    BackgroundWorkCompleted {
        work: BackgroundWork,
    },
    BackgroundWorkFailed {
        work: BackgroundWork,
    },
    BackgroundWorkCancelled {
        work: BackgroundWork,
    },
    /// An idle session resumed on its own because background work finished.
    /// Clients may surface `message`; the wake turn itself is never rendered.
    BackgroundWorkContinue {
        message: String,
        #[serde(default)]
        work: Vec<BackgroundWork>,
    },
    SessionEnd,
    SessionTitleUpdated {
        title: String,
    },
    SessionApprovalModeUpdated {
        #[serde(default, rename = "approvalMode", alias = "approval_mode")]
        approval_mode: String,
    },
    Error {
        error: console_proto::ErrorPayload,
    },
    /// The session's queue of next-turn prompts changed (queued, edited, removed, or cleared).
    QueueUpdated {
        #[serde(rename = "queuedPrompt")]
        queued_prompt: Option<QueuedPrompt>,
        #[serde(default, rename = "queuedPrompts")]
        queued_prompts: Option<Vec<QueuedPrompt>>,
        /// Set when the queued prompt started running, not when it was cleared.
        #[serde(default)]
        drained: bool,
    },
    /// Estimated context-window occupancy after a turn.
    ContextUpdate {
        context: super::ContextSnapshot,
    },
}

/// Canonical wire type from the shared protobuf schema
/// (proto/console/v1/event.proto). The oneof holds scalars directly so the
/// wire stays {"part":{"text":"..."}} — one arm per delta, exactly what the
/// server emits. Match on [`ModelStreamPartKind`] to discriminate.
pub use console_proto::ModelStreamPart;
/// Re-exported for match arms on the stream-part oneof.
pub use console_proto::model_stream_part::Part as ModelStreamPartKind;

/// Canonical wire type from the shared protobuf schema
/// (proto/console/v1/event.proto): the error frame carries one string.
/// The old hand shape's data field was never populated server-side.
pub use console_proto::ErrorPayload;
