use std::sync::Arc;
use std::sync::OnceLock;

use super::model::ThinkingLevel;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeStruct};

// Canonical wire types from the shared protobuf schema
// (proto/console/v1/message.proto). These hand-written message types are the
// transcript RENDER models: the UI constructs them optimistically, mutates
// them while streaming, and matches on them everywhere. They decode from the
// wire through from_proto constructors below — never derive wire serde.
// Browser annotations are kept on the render model so chips, history
// recall, and queued prompts preserve them (plan §8.4 C).
pub use console_proto::agent_message::Message as ProtoMessageEvent;
pub use console_proto::assistant_content_part::Part as ProtoPartEvent;
pub use console_proto::{
    AgentAssistantMessage as ProtoAssistantMessage, AgentMessage as ProtoAgentMessage,
    AgentUserMessage as ProtoAgentUserMessage, AskQuestionRequest as ProtoAskQuestionRequest,
    AssistantContentPart as ProtoContentPart, BrowserAnnotation as ProtoBrowserAnnotation,
    BrowserAnnotationRect as ProtoBrowserAnnotationRect, ErrorPayload as ProtoErrorPayload,
    ImageAttachment as ProtoImageAttachment, ToolCall as ProtoToolCall,
    ToolResult as ProtoToolResult,
};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageAttachment {
    pub data: String,
    pub mime_type: String,
    /// Server path once the composer has uploaded the image. `data` stays for
    /// local rendering; requests carry only the path.
    #[serde(default)]
    pub path: Option<String>,
}

impl Serialize for ImageAttachment {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut out = serializer.serialize_struct("ImageAttachment", 2)?;
        match &self.path {
            Some(path) => out.serialize_field("path", path)?,
            None => out.serialize_field("data", &self.data)?,
        }
        out.serialize_field("mimeType", &self.mime_type)?;
        out.end()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RectDimensions {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserElementAnnotation {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_location: Option<String>,
    pub selector: String,
    pub html_snippet: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions: Option<RectDimensions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessible_name: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub computed_styles: std::collections::BTreeMap<String, String>,
    pub user_comment: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot_base64: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantMessage {
    #[serde(default)]
    pub id: Option<String>,
    pub content: Vec<AssistantContentPart>,
    #[serde(default)]
    pub stop_reason: Option<String>,
    #[serde(default)]
    pub created_at: Option<i64>,
    /// Output throughput for the turn, computed and gated by the Go server
    /// (output + reasoning tokens over provider-active stream time). Absent
    /// when the provider reported no usage or the stream was too short.
    #[serde(default, rename = "tokPerSec")]
    pub tok_per_sec: Option<f64>,
}

/// Decode helpers from the canonical wire shape into the render models.
fn decode_json_bytes(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).unwrap_or(serde_json::Value::Null)
}

fn opt_string(s: String) -> Option<String> {
    if s.is_empty() { None } else { Some(s) }
}

impl AssistantMessage {
    /// Decode a turn-close payload from the canonical wire shape. Same
    /// normalization as the transcript path (empty id/stop_reason fall back
    /// to None); the turn carries no timestamp on the wire.
    pub fn from_proto_assistant(msg: &ProtoAssistantMessage) -> Self {
        AssistantMessage {
            id: opt_string(msg.id.clone()),
            content: msg
                .content
                .iter()
                .filter_map(content_part_from_proto)
                .collect(),
            stop_reason: opt_string(msg.stop_reason.clone()),
            created_at: None,
            tok_per_sec: msg.tok_per_sec,
        }
    }
}

impl AgentMessage {
    /// Render message from a bare wire user message (the turnStart payload):
    /// the wire carries no timestamp, so the caller stamps it; the id rides
    /// separately on the event and is passed in. Mirrors the user arm of
    /// `from_proto`.
    pub fn user_from_proto(
        u: &ProtoAgentUserMessage,
        id: Option<String>,
        created_at: Option<i64>,
    ) -> Self {
        AgentMessage::User {
            id,
            content: u.content.clone(),
            attachments: if u.attachments.is_empty() {
                None
            } else {
                Some(
                    u.attachments
                        .iter()
                        .map(|a| ImageAttachment {
                            data: a.data.clone(),
                            mime_type: a.mime_type.clone(),
                            path: None,
                        })
                        .collect(),
                )
            },
            context_files: if u.context_files.is_empty() {
                None
            } else {
                Some(u.context_files.clone())
            },
            annotations: if u.annotations.is_empty() {
                None
            } else {
                Some(
                    u.annotations
                        .iter()
                        .map(|a| BrowserElementAnnotation {
                            id: a.id.clone(),
                            session_id: a.session_id.clone(),
                            url: a.url.clone(),
                            title: a.title.clone(),
                            component_name: a.component_name.clone(),
                            source_location: a.source_location.clone(),
                            selector: a.selector.clone(),
                            html_snippet: a.html_snippet.clone(),
                            dimensions: a.dimensions.as_ref().map(|d| RectDimensions {
                                x: d.x,
                                y: d.y,
                                width: d.width,
                                height: d.height,
                            }),
                            role: a.role.clone(),
                            accessible_name: a.accessible_name.clone(),
                            computed_styles: a
                                .computed_styles
                                .iter()
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect(),
                            user_comment: a.user_comment.clone(),
                            screenshot_base64: a.screenshot_base64.clone(),
                        })
                        .collect(),
                )
            },
            created_at,
            approval_mode: u.approval_mode.clone(),
            source: u.source.clone(),
            source_provider: u.source_provider.clone(),
            display_text: None,
            mentions: Vec::new(),
        }
    }

    pub fn from_proto(msg: ProtoAgentMessage) -> Option<Self> {
        match msg.message? {
            ProtoMessageEvent::User(u) => Some(AgentMessage::User {
                id: msg.id.clone(),
                content: u.content.clone(),
                attachments: if u.attachments.is_empty() {
                    None
                } else {
                    Some(
                        u.attachments
                            .iter()
                            .map(|a| ImageAttachment {
                                data: a.data.clone(),
                                mime_type: a.mime_type.clone(),
                                path: None,
                            })
                            .collect(),
                    )
                },
                context_files: if u.context_files.is_empty() {
                    None
                } else {
                    Some(u.context_files.clone())
                },
                annotations: if u.annotations.is_empty() {
                    None
                } else {
                    Some(
                        u.annotations
                            .iter()
                            .map(|a| BrowserElementAnnotation {
                                id: a.id.clone(),
                                session_id: a.session_id.clone(),
                                url: a.url.clone(),
                                title: a.title.clone(),
                                component_name: a.component_name.clone(),
                                source_location: a.source_location.clone(),
                                selector: a.selector.clone(),
                                html_snippet: a.html_snippet.clone(),
                                dimensions: a.dimensions.as_ref().map(|d| RectDimensions {
                                    x: d.x,
                                    y: d.y,
                                    width: d.width,
                                    height: d.height,
                                }),
                                role: a.role.clone(),
                                accessible_name: a.accessible_name.clone(),
                                computed_styles: a
                                    .computed_styles
                                    .iter()
                                    .map(|(k, v)| (k.clone(), v.clone()))
                                    .collect(),
                                user_comment: a.user_comment.clone(),
                                screenshot_base64: a.screenshot_base64.clone(),
                            })
                            .collect(),
                    )
                },
                created_at: msg.created_at,
                approval_mode: u.approval_mode,
                source: u.source,
                source_provider: u.source_provider,
                display_text: u.display_text,
                mentions: u.mentions,
            }),
            ProtoMessageEvent::Assistant(a) => Some(AgentMessage::Assistant {
                id: opt_string(a.id.clone()),
                content: a
                    .content
                    .iter()
                    .filter_map(content_part_from_proto)
                    .collect(),
                stop_reason: opt_string(a.stop_reason.clone()),
                created_at: msg.created_at,
                tok_per_sec: a.tok_per_sec,
            }),
            ProtoMessageEvent::ToolResult(t) => Some(AgentMessage::ToolResult {
                results: t.results.iter().map(ToolResult::from_proto).collect(),
                created_at: msg.created_at,
            }),
        }
    }
}

fn content_part_from_proto(part: &ProtoContentPart) -> Option<AssistantContentPart> {
    match part.part.as_ref()? {
        ProtoPartEvent::Text(t) => Some(AssistantContentPart::Text {
            text: t.text.clone(),
            thought_signature: t.thought_signature.clone(),
        }),
        ProtoPartEvent::Thinking(t) => Some(AssistantContentPart::Thinking {
            text: t.text.clone(),
        }),
        ProtoPartEvent::ToolCall(c) => Some(AssistantContentPart::ToolCall {
            call: ToolCall::from_proto(c),
        }),
        ProtoPartEvent::Image(i) => Some(AssistantContentPart::Image {
            data: i.data.clone(),
            mime_type: i.mime_type.clone(),
        }),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "camelCase")]
pub enum AgentMessage {
    #[serde(rename = "user")]
    User {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        content: String,
        #[serde(default)]
        attachments: Option<Vec<ImageAttachment>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "contextFiles"
        )]
        context_files: Option<Vec<String>>,
        #[serde(default)]
        annotations: Option<Vec<BrowserElementAnnotation>>,
        #[serde(default, rename = "createdAt")]
        created_at: Option<i64>,
        /// Mode the turn ran under; `None` for messages stored before the
        /// server recorded it, which must not read as any particular mode.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "approvalMode"
        )]
        approval_mode: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
        /// Provider of the session that sent an inter-session prompt,
        /// alongside a "Message from <title>" source.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "sourceProvider"
        )]
        source_provider: Option<String>,
        /// Server-resolved display text (file-comment blocks stripped).
        /// Present on loaded turns; absent for live/optimistic messages.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "displayText"
        )]
        display_text: Option<String>,
        /// Server-resolved mention chips (ranges into display_text) plus
        /// file-comment chips (kind=file_comment, empty range).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<console_proto::MessageMention>,
    },
    #[serde(rename = "assistant")]
    Assistant {
        #[serde(default)]
        id: Option<String>,
        content: Vec<AssistantContentPart>,
        #[serde(default, rename = "stopReason")]
        stop_reason: Option<String>,
        #[serde(default, rename = "createdAt")]
        created_at: Option<i64>,
        /// Server-computed output throughput for the turn; absent when the
        /// server could not measure it.
        #[serde(default, rename = "tokPerSec")]
        tok_per_sec: Option<f64>,
    },
    #[serde(rename = "toolResult")]
    ToolResult {
        #[serde(default)]
        results: Vec<ToolResult>,
        #[serde(default, rename = "createdAt")]
        created_at: Option<i64>,
    },
    /// Client-side marker where a server-initiated wake turn (finished
    /// background work) begins. Never produced by `from_proto` or received
    /// from the server; inserted into the transcript to split run-block
    /// grouping so wake-turn tool calls don't merge into the previous
    /// user message's activity.
    #[serde(rename = "runBoundary")]
    RunBoundary {
        /// Divider label — the `backgroundWorkContinue` message verbatim.
        #[serde(default, skip_serializing)]
        label: String,
        /// Wake time in unix seconds; seeds the segment's elapsed timer.
        #[serde(default, skip_serializing)]
        at: Option<i64>,
    },
}

/// One recorded wake turn for a session: when a `backgroundWorkContinue`
/// frame arrived and what it said. Kept per session so run boundaries can be
/// rebuilt after history reloads (the frame itself is live-only).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeRecord {
    pub message: String,
    /// Wake time, unix seconds.
    pub at: i64,
}

impl WakeRecord {
    pub fn new(message: String, at: i64) -> Self {
        let at = if at > 10_000_000_000 { at / 1000 } else { at };
        Self { message, at }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AssistantContentPart {
    #[serde(rename = "text")]
    Text {
        text: String,
        #[serde(rename = "thoughtSignature")]
        thought_signature: Option<String>,
    },
    #[serde(rename = "thinking")]
    Thinking { text: String },
    #[serde(rename = "toolCall")]
    ToolCall { call: ToolCall },
    #[serde(rename = "image")]
    Image {
        data: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub arguments: serde_json::Value,
    #[serde(default)]
    pub thought_signature: Option<String>,
    /// Server-classified presentation fields (see
    /// proto/console/v1/message.proto). Absent in old stored sessions,
    /// where callers fall back to the native console-shared tables.
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub kind_flags: Option<u32>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    /// Message to load the arguments from on expand, when a history page left
    /// them out.
    #[serde(default)]
    pub arguments_message_id: Option<String>,
}

/// What a history page left out of one tool call, by the message holding it.
#[derive(Clone, Debug)]
pub struct OmittedBodies {
    pub call_id: String,
    pub arguments_message_id: Option<String>,
    pub result_message_id: Option<String>,
}

// Kind flag bits matching the server's tools.ToolKindFlags
// (apps/server-go/internal/agent/tools/classify.go).
pub const KIND_EDIT: u32 = 1;
pub const KIND_WRITE: u32 = 2;
pub const KIND_READ: u32 = 4;
pub const KIND_FILE_TARGET: u32 = 8;
pub const KIND_SUBAGENT: u32 = 16;

impl ToolCall {
    /// Decode from the canonical wire shape (arguments arrive as raw JSON
    /// bytes carrying UTF-8). Infallible: every field has a default.
    pub fn from_proto(msg: &ProtoToolCall) -> Self {
        ToolCall {
            id: msg.id.clone(),
            name: msg.name.clone(),
            arguments: decode_json_bytes(&msg.arguments),
            thought_signature: msg.thought_signature.clone(),
            label: msg.label.clone(),
            kind_flags: msg.kind_flags,
            icon: msg.icon.clone(),
            summary: msg.summary.clone(),
            arguments_message_id: None,
        }
    }

    fn kind_flag(&self, flag: u32) -> bool {
        self.kind_flags.is_some_and(|f| f & flag != 0)
    }

    pub fn is_edit(&self) -> bool {
        self.kind_flag(KIND_EDIT)
    }

    pub fn is_write(&self) -> bool {
        self.kind_flag(KIND_WRITE)
    }

    pub fn is_read(&self) -> bool {
        self.kind_flag(KIND_READ)
    }

    pub fn is_file_target(&self) -> bool {
        self.kind_flag(KIND_FILE_TARGET)
    }

    pub fn is_subagent(&self) -> bool {
        self.kind_flag(KIND_SUBAGENT)
    }

    /// Display label: the server-derived field. Old sessions predating
    /// classification fall back to the raw name.
    pub fn display_label(&self) -> String {
        self.label.clone().unwrap_or_else(|| self.name.clone())
    }
}

/// Canonical wire type from the shared protobuf schema
/// (proto/console/v1/event.proto): the id+name preview inside stream parts.
/// Args arrive separately with the toolExecutionStart frame.
pub use console_proto::MessageMention;
pub use console_proto::ToolCallPreview;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub tool_call_id: String,
    #[serde(default)]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub content: serde_json::Value,
    #[serde(default)]
    pub is_error: Option<bool>,
    /// Client-rendered artifact (workspace image). Never sent to a model
    /// provider; a malformed spec decodes to `None`.
    #[serde(default)]
    pub visual: Option<VisualArtifact>,
    /// Client-rendered HTML page artifact. Never sent to a model provider.
    #[serde(default)]
    pub html: Option<HtmlArtifact>,
    /// MCP App view the result renders in. Never sent to a model provider.
    #[serde(default)]
    pub mcp_app: Option<McpAppArtifact>,
    /// Length of a body the server left out of a history page; 0 when the
    /// content is inline.
    #[serde(default)]
    pub omitted_size: u32,
    /// Message holding the full body, used to fetch it on expand.
    #[serde(default)]
    pub result_message_id: Option<String>,
    /// Tool calls a code script made, in start order.
    #[serde(default)]
    pub calls: Vec<InnerCall>,
}

pub use console_proto::InnerCall;

/// A versioned visual spec riding on a tool result. The raw JSON and its
/// parsed form are shared across clones, so rebuilding a transcript row never
/// copies the inline image payload or parses it again.
#[derive(Clone, Debug)]
pub struct VisualArtifact {
    pub version: u32,
    inner: Arc<VisualArtifactInner>,
}

#[derive(Debug)]
struct VisualArtifactInner {
    spec: serde_json::Value,
    parsed: OnceLock<super::visual::VisualParse>,
}

impl VisualArtifact {
    pub fn new(version: u32, spec: serde_json::Value) -> Self {
        Self {
            version,
            inner: Arc::new(VisualArtifactInner {
                spec,
                parsed: OnceLock::new(),
            }),
        }
    }

    pub(crate) fn spec(&self) -> &serde_json::Value {
        &self.inner.spec
    }

    pub(crate) fn parsed(&self) -> &OnceLock<super::visual::VisualParse> {
        &self.inner.parsed
    }
}

impl Serialize for VisualArtifact {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut artifact = serializer.serialize_struct("VisualArtifact", 2)?;
        artifact.serialize_field("version", &self.version)?;
        artifact.serialize_field("spec", &self.inner.spec)?;
        artifact.end()
    }
}

impl<'de> Deserialize<'de> for VisualArtifact {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            version: u32,
            spec: serde_json::Value,
        }
        let wire = Wire::deserialize(deserializer)?;
        Ok(Self::new(wire.version, wire.spec))
    }
}

/// An HTML page artifact attached to a `render` tool result.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HtmlArtifact {
    pub path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub snapshot: Option<Vec<u8>>,
}

/// An MCP App attached to a tool result: the `ui://` view its MCP server
/// declared for the tool, plus the call's input and result the view is handed.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpAppArtifact {
    pub server_id: String,
    pub tool: String,
    pub resource_uri: String,
    #[serde(default)]
    pub tool_input: serde_json::Value,
    #[serde(default)]
    pub tool_result: serde_json::Value,
}

fn mcp_app_from_proto(msg: &ProtoToolResult) -> Option<McpAppArtifact> {
    let a = msg.mcp_app.as_ref()?;
    if a.server_id.is_empty() || a.resource_uri.is_empty() {
        return None;
    }
    Some(McpAppArtifact {
        server_id: a.server_id.clone(),
        tool: a.tool_name.clone(),
        resource_uri: a.resource_uri.clone(),
        tool_input: serde_json::from_slice(&a.tool_input).unwrap_or(serde_json::Value::Null),
        tool_result: serde_json::from_slice(&a.tool_result).unwrap_or(serde_json::Value::Null),
    })
}

fn visual_from_proto(msg: &ProtoToolResult) -> Option<VisualArtifact> {
    let v = msg.visual.as_ref()?;
    let spec: serde_json::Value = serde_json::from_slice(&v.spec).ok()?;
    Some(VisualArtifact::new(v.version, spec))
}

fn html_from_proto(msg: &ProtoToolResult) -> Option<HtmlArtifact> {
    let h = msg.html.as_ref()?;
    if h.path.is_empty() {
        return None;
    }
    Some(HtmlArtifact {
        path: h.path.clone(),
        title: h.title.clone(),
        height: h.height,
        snapshot: h.snapshot.as_ref().filter(|b| !b.is_empty()).cloned(),
    })
}

impl ToolResult {
    /// Decode from the canonical wire shape (content arrives as raw JSON
    /// bytes carrying UTF-8). Infallible: every field has a default.
    pub fn from_proto(msg: &ProtoToolResult) -> Self {
        ToolResult {
            tool_call_id: msg.tool_call_id.clone(),
            tool_name: msg.tool_name.clone(),
            content: decode_json_bytes(&msg.content),
            is_error: msg.is_error,
            visual: visual_from_proto(msg),
            html: html_from_proto(msg),
            mcp_app: mcp_app_from_proto(msg),
            omitted_size: 0,
            result_message_id: None,
            calls: msg.calls.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskQuestionRequest {
    pub request_id: String,
    pub question: String,
    pub options: Option<Vec<String>>,
    pub is_multi_select: Option<bool>,
    pub skippable: Option<bool>,
    pub batch_id: Option<String>,
}

impl AskQuestionRequest {
    /// Decode from the canonical wire shape. Empty options and false
    /// is_multi_select map back to None, matching the old omitempty;
    /// skippable is always set server-side, so it stays Some.
    pub fn from_proto(msg: &ProtoAskQuestionRequest) -> Self {
        AskQuestionRequest {
            request_id: msg.request_id.clone(),
            question: msg.question.clone(),
            options: if msg.options.is_empty() {
                None
            } else {
                Some(msg.options.clone())
            },
            is_multi_select: if msg.is_multi_select {
                Some(true)
            } else {
                None
            },
            skippable: msg.skippable,
            batch_id: msg.batch_id.clone(),
        }
    }
}

/// Canonical wire types from the shared protobuf schema
/// (proto/console/v1/session.proto). Activity args cross as raw JSON bytes;
/// counts narrow to i32 and stay JSON numbers; timestamps encode as strings.
pub use console_proto::{SubagentActivityItem, SubagentInfo};

// Canonical wire types from the shared protobuf schema for the subagent
// lifecycle EVENT frames: fields stay flattened under the frame's type tag
// (no nested payload object), matching the old wire.
pub use console_proto::{SubagentActivityEvent, SubagentEndEvent, SubagentStartEvent};

/// Canonical wire type from the shared protobuf schema
/// (proto/console/v1/session.proto). The queueUpdated SSE frame stays
/// hand-shaped until the event stream migrates, but its nested queuedPrompt
/// payload decodes through this same type.
///
/// Wire notes: created_at is the server's RFC3339 string (not millis);
/// thinking_level is desktop-optimistic (pane default on the local card) —
/// the server never populates it. The ThinkingLevel enum stays client-side
/// with conversion at the boundary (helpers below).
pub use console_proto::QueuedPrompt;

/// Boundary conversions between the render [`ImageAttachment`] and the wire
/// shape. Both are `{data, mimeType}`; only the container differs
/// (`Option<Vec>` locally, bare `Vec` on the wire where empty means absent).
pub fn queued_attachments_to_proto(
    items: Option<Vec<ImageAttachment>>,
) -> Vec<ProtoImageAttachment> {
    items
        .unwrap_or_default()
        .into_iter()
        .map(|a| ProtoImageAttachment {
            data: a.data,
            mime_type: a.mime_type,
        })
        .collect()
}

pub fn queued_attachments_from_proto(
    items: &[ProtoImageAttachment],
) -> Option<Vec<ImageAttachment>> {
    if items.is_empty() {
        None
    } else {
        Some(
            items
                .iter()
                .map(|a| ImageAttachment {
                    data: a.data.clone(),
                    mime_type: a.mime_type.clone(),
                    path: None,
                })
                .collect(),
        )
    }
}
pub fn queued_annotations_to_proto(
    items: Option<Vec<BrowserElementAnnotation>>,
) -> Vec<ProtoBrowserAnnotation> {
    items
        .unwrap_or_default()
        .into_iter()
        .map(|a| ProtoBrowserAnnotation {
            id: a.id,
            session_id: a.session_id,
            url: a.url,
            title: a.title,
            component_name: a.component_name,
            source_location: a.source_location,
            selector: a.selector,
            html_snippet: a.html_snippet,
            dimensions: a.dimensions.map(|d| ProtoBrowserAnnotationRect {
                x: d.x,
                y: d.y,
                width: d.width,
                height: d.height,
            }),
            role: a.role,
            accessible_name: a.accessible_name,
            computed_styles: a
                .computed_styles
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            user_comment: a.user_comment,
            screenshot_base64: a.screenshot_base64,
        })
        .collect()
}

pub fn queued_annotations_from_proto(
    items: &[ProtoBrowserAnnotation],
) -> Option<Vec<BrowserElementAnnotation>> {
    if items.is_empty() {
        None
    } else {
        Some(
            items
                .iter()
                .map(|a| BrowserElementAnnotation {
                    id: a.id.clone(),
                    session_id: a.session_id.clone(),
                    url: a.url.clone(),
                    title: a.title.clone(),
                    component_name: a.component_name.clone(),
                    source_location: a.source_location.clone(),
                    selector: a.selector.clone(),
                    html_snippet: a.html_snippet.clone(),
                    dimensions: a.dimensions.as_ref().map(|d| RectDimensions {
                        x: d.x,
                        y: d.y,
                        width: d.width,
                        height: d.height,
                    }),
                    role: a.role.clone(),
                    accessible_name: a.accessible_name.clone(),
                    computed_styles: a
                        .computed_styles
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                    user_comment: a.user_comment.clone(),
                    screenshot_base64: a.screenshot_base64.clone(),
                })
                .collect(),
        )
    }
}

/// Boundary conversions between [`ThinkingLevel`] and its wire string.
/// Unknown strings fall back to None, matching the old default.
pub fn queued_thinking_to_proto(level: Option<ThinkingLevel>) -> Option<String> {
    level.as_ref().map(|l| l.as_str().to_string())
}

pub fn queued_thinking_from_proto(raw: Option<&str>) -> Option<ThinkingLevel> {
    raw.and_then(ThinkingLevel::from_str)
}

/// Repeated strings cross as a bare `Vec` on the wire (empty means absent);
/// back to `None` when empty, preserving the old omit-when-empty requests.
pub fn queued_strings_from_proto(items: &[String]) -> Option<Vec<String>> {
    if items.is_empty() {
        None
    } else {
        Some(items.to_vec())
    }
}
