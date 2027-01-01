// Conversation message types. Field names are part of the persisted session
// storage format, so they must stay stable.
package loop

import (
	"path/filepath"
	"strings"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

type MessageRole string

const (
	RoleUser       MessageRole = "user"
	RoleAssistant  MessageRole = "assistant"
	RoleToolResult MessageRole = "toolResult"
)

type StopReason string

const (
	StopStop    StopReason = "stop"
	StopToolUse StopReason = "toolUse"
	StopError   StopReason = "error"
	StopMaxTok  StopReason = "maxTokens"
)

// Parts of an assistant message.
type TextPart struct {
	Type string `json:"type"` // "text"
	Text string `json:"text"`
	// ThoughtSignature is Gemini's opaque reasoning-continuity token,
	// echoed back verbatim on replay. Unused by Claude/Codex.
	ThoughtSignature string `json:"thoughtSignature,omitempty"`
}

type ThinkingPart struct {
	Type string `json:"type"` // "thinking"
	Text string `json:"text"`
	// Signature is the provider's reasoning-continuity token (Devin's
	// thinking signature), echoed back verbatim on replay.
	Signature string `json:"signature,omitempty"`
}

// CacheRetention mirrors @console/types CacheRetention: prompt-cache tier.
type CacheRetention string

const (
	CacheShort CacheRetention = "short"
	CacheLong  CacheRetention = "long"
	CacheNone  CacheRetention = "none"
)

// CacheStatus mirrors @console/types CacheStatus.
type CacheStatus string

const (
	CacheHit         CacheStatus = "hit"
	CacheMiss        CacheStatus = "miss"
	CacheWrite       CacheStatus = "write"
	CacheUnknown     CacheStatus = "unknown"
	CacheUnsupported CacheStatus = "unsupported"
)

// TurnUsage is the normalized per-turn token usage with cache breakdown.
type TurnUsage struct {
	Input           int         `json:"input"`
	CacheRead       int         `json:"cacheRead"`
	CacheWrite      int         `json:"cacheWrite"`
	Output          int         `json:"output"`
	ReasoningTokens *int        `json:"reasoningTokens,omitempty"`
	TotalTokens     int         `json:"totalTokens"`
	CacheStatus     CacheStatus `json:"cacheStatus"`
}

type ToolCallPart struct {
	Type string         `json:"type"` // "toolCall"
	Call tools.ToolCall `json:"call"`
}

// WakeReport is a session that ended, as a report wake lists it.
type WakeReport struct {
	SessionID string `json:"sessionId"`
	Title     string `json:"title"`
	State     string `json:"state"`
}

type UserMessage struct {
	Role         MessageRole               `json:"role"`
	Content      string                    `json:"content"`
	ContextFiles []string                  `json:"contextFiles,omitempty"`
	Attachments  []ImageAttachment         `json:"attachments,omitempty"`
	Annotations  []types.BrowserAnnotation `json:"annotations,omitempty"`
	// Synthetic marks a server-injected turn (e.g. background work finished)
	// that the model sees but clients never render.
	Synthetic bool `json:"synthetic,omitempty"`
	// Source tags server-initiated turns (e.g. "automation", "webhook") so
	// transcripts distinguish them from user-typed prompts.
	Source string `json:"source,omitempty"`
	// SourceProvider is the provider of the session that sent an
	// inter-session prompt ("Message from <title>"), so clients can show
	// the sender's mark. Display only; never sent to a model.
	SourceProvider string `json:"sourceProvider,omitempty"`
	// SourceSessionID is the session that sent it, and SourceServerID the server
	// that one is on when it is not this one. Display only.
	SourceSessionID string `json:"sourceSessionId,omitempty"`
	SourceServerID  string `json:"sourceServerId,omitempty"`
	// Reports are the sessions a report wake is about. Display only.
	Reports []WakeReport `json:"reports,omitempty"`
	// ApprovalMode is the mode the turn ran under, kept for display only.
	ApprovalMode string `json:"approvalMode,omitempty"`
	// WakeLabel is the human label for a synthetic wake turn.
	WakeLabel string `json:"wakeLabel,omitempty"`
	// PromptUpdate is what changed in the system prompt sections since the
	// previous turn. It is shown to the model only (see materializeUserMessage).
	PromptUpdate string `json:"promptUpdate,omitempty"`
}

// RenderedAnnotations returns the <browser_annotation> markup for a set of
// annotations, or "" when there is nothing to send. Token estimators use it to
// measure what the model actually receives, since the materializer appends
// exactly this text to the message content.
func RenderedAnnotations(annotations []types.BrowserAnnotation) string {
	return renderAnnotations(annotations)
}

// materializeUserMessage keeps the persisted/displayed message clean while
// giving the model the selected paths in the same text form used previously.
// Context files are relative to the session working directory; tools resolve
// them when they are actually used. Browser annotations are rendered as
// <browser_annotation> blocks the same way, so the stored message keeps the
// structured fields and only the agent-facing copy grows the markup.
func materializeUserMessage(user UserMessage) UserMessage {
	if user.PromptUpdate != "" {
		user.Content = TailText(user.PromptUpdate) + "\n\n" + user.Content
		user.PromptUpdate = ""
	}
	if len(user.ContextFiles) == 0 && len(user.Annotations) == 0 {
		return user
	}
	if refs := strings.Join(contextFileRefs(user.ContextFiles), ""); refs != "" {
		user.Content += "\n" + refs
	}
	if blocks := renderAnnotations(user.Annotations); blocks != "" {
		user.Content += blocks
	}
	// Annotation screenshots travel as image parts; the stored message keeps
	// them on the annotation only, so copy before appending.
	var shots []ImageAttachment
	for _, a := range user.Annotations {
		if a.ImageBase64 != "" {
			shots = append(shots, ImageAttachment{Data: a.ImageBase64, MimeType: "image/png"})
		}
	}
	if len(shots) > 0 {
		user.Attachments = append(append([]ImageAttachment{}, user.Attachments...), shots...)
	}
	return user
}

func contextFileRefs(paths []string) []string {
	refs := make([]string, 0, len(paths))
	for _, path := range paths {
		// Skill, chat and image chips are already in the prompt text; the prefix
		// only lets clients redraw them.
		if strings.HasPrefix(path, "skill:") || strings.HasPrefix(path, "chat:") || strings.HasPrefix(path, "image:") || strings.HasPrefix(path, "model:") {
			continue
		}
		refs = append(refs, "   "+path+" ")
		if needsViewMedia(path) {
			refs = append(refs, " (Call viewMedia on this path to inspect it; the path alone has no media content.)")
		}
	}
	return refs
}

func needsViewMedia(path string) bool {
	ext := strings.ToLower(filepath.Ext(path))
	switch ext {
	case ".pdf", ".mp3", ".wav", ".flac", ".ogg", ".m4a", ".aac", ".mp4", ".mov", ".avi", ".mkv", ".webm":
		return true
	default:
		return false
	}
}

// MaterializeHistory returns the agent-facing copy of stored history. The
// original messages remain untouched so session reloads keep clean content
// and exact contextFiles metadata.
func MaterializeHistory(history []any) []any {
	materialized := make([]any, 0, len(history))
	for _, message := range history {
		switch user := message.(type) {
		case UserMessage:
			materialized = append(materialized, materializeUserMessage(user))
		case *UserMessage:
			if user == nil {
				materialized = append(materialized, message)
				continue
			}
			copy := materializeUserMessage(*user)
			materialized = append(materialized, &copy)
		default:
			materialized = append(materialized, message)
		}
	}
	return materialized
}

// MaterializeUserMessage returns the agent-facing copy for a new turn.
func MaterializeUserMessage(user UserMessage) UserMessage {
	return materializeUserMessage(user)
}

// imageOmissionNote replaces dropped image attachments in provider-bound
// history, matching oh-my-pi's "[image omitted: the active model does not
// support image input]" placeholder.
const imageOmissionNote = "[image omitted: the active model does not support image input]"

// stripUserImages returns a copy of history where every user message's image
// attachments are replaced by a single omission note in the content. Only
// the provider-facing copy is sanitized; persisted messages keep their
// images for display and later vision-capable turns.
func stripUserImages(history []any) []any {
	out := make([]any, 0, len(history))
	for _, message := range history {
		switch user := message.(type) {
		case UserMessage:
			out = append(out, stripUserMessageImages(user))
		case *UserMessage:
			if user == nil {
				out = append(out, message)
				continue
			}
			copy := stripUserMessageImages(*user)
			out = append(out, &copy)
		default:
			out = append(out, message)
		}
	}
	return out
}

func stripUserMessageImages(user UserMessage) UserMessage {
	if len(user.Attachments) == 0 {
		return user
	}
	user.Attachments = nil
	if !strings.Contains(user.Content, imageOmissionNote) {
		if strings.TrimSpace(user.Content) == "" {
			user.Content = imageOmissionNote
		} else {
			user.Content += "\n\n" + imageOmissionNote
		}
	}
	return user
}

// ImageAttachment is base64 image data sent inline with a user message.
type ImageAttachment struct {
	Data     string `json:"data"`
	MimeType string `json:"mimeType"`
}

type AssistantMessage struct {
	Role       MessageRole `json:"role"`
	ID         string      `json:"id"`
	Content    []any       `json:"content"` // TextPart | ThinkingPart | ToolCallPart
	StopReason StopReason  `json:"stopReason"`
	Usage      *TurnUsage  `json:"usage,omitempty"`
	// TokPerSec is this turn's output throughput, computed in turnOnce from
	// Usage over the provider-active stream time. Nil when it would be
	// meaningless (no usage reported, no output, or a sub-second stream).
	TokPerSec *float64 `json:"tokPerSec,omitempty"`
}

type ToolResultMessage struct {
	Role    MessageRole        `json:"role"`
	Results []tools.ToolResult `json:"results"`
}

// messageJSON wraps any message for storage (role discriminator + payload).
func messageJSON(v any) json.RawMessage {
	raw, err := json.Marshal(v)
	if err != nil {
		return json.RawMessage(`{"role":"user","content":"unserializable message"}`)
	}
	return raw
}

// ApplyModeNotices returns history with mode instructions attached to the user
// message where the mode starts or changes: the first message that records a
// mode, and any later one whose mode differs from the message before it. The
// result depends only on the history, so it is identical on every request and
// the cached prefix never shifts. Messages without a recorded mode are left
// alone. The stored messages are not modified.
func ApplyModeNotices(history []any, notice func(mode string) string) []any {
	if notice == nil {
		return history
	}
	out := make([]any, len(history))
	copy(out, history)
	prev := ""
	for i, message := range out {
		var user UserMessage
		switch u := message.(type) {
		case UserMessage:
			user = u
		case *UserMessage:
			if u == nil {
				continue
			}
			user = *u
		default:
			continue
		}
		if user.ApprovalMode == "" || user.ApprovalMode == prev {
			continue
		}
		prev = user.ApprovalMode
		text := strings.TrimSpace(notice(user.ApprovalMode))
		if text == "" {
			continue
		}
		user.Content = TailText(text) + "\n\n" + user.Content
		out[i] = user
	}
	return out
}
