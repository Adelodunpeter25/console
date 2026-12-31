// Run-event wire encoding, shared by the SSE routes
// server. Every hub event maps to an (event name, JSON body) pair; the SSE
// path frames it with an `id:` sequence line while the WT path packs the
// body bytes into a WtFrame payload — both byte-identical bodies, so client
// parsers are shared across transports.
//
// Payloads source every structured field from generated console.v1 types via
// protojson. Map envelopes here are map[string]any (fiber.Map is the same
// underlying type); encoding/json sorts map keys, so output is deterministic.
package run

import (
	"github.com/MoeForge/moego/json"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	backgroundsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"
)

var wireProtoMarshal = protojson.MarshalOptions{}

// MarshalProtoList encodes a slice of messages as a JSON array of protojson
// objects.
func MarshalProtoList[T proto.Message](items []T) (json.RawMessage, error) {
	elements := make([]json.RawMessage, 0, len(items))
	for _, item := range items {
		raw, err := wireProtoMarshal.Marshal(item)
		if err != nil {
			return nil, err
		}
		elements = append(elements, raw)
	}
	return json.Marshal(elements)
}

// modelStreamPartFrame is the one wire frame emitted per model token, so it
// is a struct rather than a map: encoding/json reflects over maps and sorts
// their keys on every call. The part itself is protojson (shared schema).
type modelStreamPartFrame struct {
	Type string          `json:"type"`
	Part json.RawMessage `json:"part"`
}

// QueuedPromptToProto converts a staged prompt row to the canonical wire
// type. Attachments/annotations reuse the message schema; created_at stays
// the RFC3339 string the server stores; empty optionals stay absent.
func QueuedPromptToProto(qp *types.QueuedPrompt) *consolev1.QueuedPrompt {
	if qp == nil {
		return nil
	}
	out := &consolev1.QueuedPrompt{
		Id: qp.ID, SessionId: qp.SessionID, Prompt: qp.Prompt, CreatedAt: qp.CreatedAt,
	}
	out.ContextFiles = append(out.ContextFiles, qp.ContextFiles...)
	for _, a := range qp.Attachments {
		out.Attachments = append(out.Attachments, &consolev1.ImageAttachment{
			Data: a.Data, MimeType: a.MimeType,
		})
	}
	for _, a := range qp.Annotations {
		out.Annotations = append(out.Annotations, loop.AnnotationToProto(a))
	}
	if qp.ModelID != "" {
		out.ModelId = &qp.ModelID
	}
	if qp.Provider != "" {
		out.Provider = &qp.Provider
	}
	if qp.ApprovalMode != "" {
		out.ApprovalMode = &qp.ApprovalMode
	}
	if qp.SourceProvider != "" {
		out.SourceProvider = &qp.SourceProvider
	}
	return out
}

// QueuedPromptData marshals a staged row for the success envelope,
// preserving the old data:null when nothing is staged.
func QueuedPromptData(qp *types.QueuedPrompt) (any, error) {
	if qp == nil {
		return nil, nil
	}
	raw, err := wireProtoMarshal.Marshal(QueuedPromptToProto(qp))
	if err != nil {
		return nil, err
	}
	return json.RawMessage(raw), nil
}

// toolCallToProto converts a live tool call to the canonical wire type,
// reusing the transcript schema: arguments cross as raw JSON bytes. Empty
// or literal-null argument payloads stay absent, as omitempty did.
func toolCallToProto(c tools.ToolCall) *consolev1.ToolCall {
	out := &consolev1.ToolCall{Id: c.ID, Name: c.Name}
	if len(c.Arguments) > 0 && string(c.Arguments) != "null" {
		out.Arguments = append([]byte(nil), c.Arguments...)
	}
	if c.ThoughtSignature != "" {
		out.ThoughtSignature = &c.ThoughtSignature
	}
	label := tools.ToolCallLabel(c.Name, c.Arguments)
	flags := tools.ToolKindFlags(c.Name)
	icon := tools.ToolIconKey(c.Name)
	summary := tools.ToolCallSummary(c.Name, c.Arguments)
	out.Label, out.KindFlags, out.Icon, out.Summary = &label, &flags, &icon, &summary
	return out
}

// toolResultToProto converts a live tool result to the canonical wire type.
// Content re-encodes from its parsed form (encoding/json sorts map keys, so
// the bytes match what the old direct marshal emitted). The loop's echoed
// call args are dropped — no client reads them (message.proto notes this
// for the transcript rows too).
func toolResultToProto(r tools.ToolResult) *consolev1.ToolResult {
	out := &consolev1.ToolResult{ToolCallId: r.ToolCallID}
	if r.ToolName != "" {
		out.ToolName = &r.ToolName
	}
	if r.Content != nil {
		if raw, err := json.Marshal(r.Content); err == nil && string(raw) != "null" {
			out.Content = raw
		}
	}
	if r.IsError {
		out.IsError = &r.IsError
	}
	if r.Visual != nil {
		out.Visual = &consolev1.VisualPart{
			Version: r.Visual.Version,
			Spec:    append([]byte(nil), r.Visual.Spec...),
		}
	}
	for _, c := range r.Calls {
		out.Calls = append(out.Calls, &consolev1.InnerCall{Tool: c.Tool, Summary: c.Summary, IsError: c.IsError})
	}
	if r.Html != nil {
		out.Html = &consolev1.HtmlPart{
			Path:     r.Html.Path,
			Title:    r.Html.Title,
			Height:   r.Html.Height,
			Snapshot: append([]byte(nil), r.Html.Snapshot...),
		}
	}
	out.McpApp = loop.McpAppToProto(r.McpApp)
	return out
}

// previewContent cuts a large result body to its first text for the live
// stream, as history pages leave such bodies out. Clients load the whole body
// by the frame's resultMessageId when the row is opened.
func previewContent(content []byte) []byte {
	text := tools.ToolResultDisplayText(content)
	const limit = 2000
	if len(text) > limit {
		text = strings.ToValidUTF8(text[:limit], "") + "\n… (preview; reopen the chat to see all of it)"
	}
	raw, err := json.Marshal(text)
	if err != nil {
		return nil
	}
	return raw
}

// SnapshotToProto converts a context-window snapshot to the canonical wire
// type. Counts narrow to int32 and stay JSON numbers.
func SnapshotToProto(snap loop.ContextSnapshot) *consolev1.ContextSnapshot {
	return &consolev1.ContextSnapshot{
		UsedTokens: int32(snap.UsedTokens), ContextWindow: int32(snap.ContextWindow),
		PercentUsed: snap.PercentUsed, ThresholdRatio: snap.ThresholdRatio,
		ModelId: snap.ModelID, Provider: snap.Provider, Source: snap.Source,
		Tone: ContextTone(snap.PercentUsed, snap.ThresholdRatio),
	}
}

// ContextTone maps context occupancy to a display severity against the
// compaction threshold (danger at/over it, warning from halfway there).
// Ported from the clients' context_tone; an unset threshold must not read
// as "always over".
func ContextTone(percent, thresholdRatio float64) string {
	if percent < 0 {
		percent = 0
	}
	if percent > 100 {
		percent = 100
	}
	threshold := 90.0
	if thresholdRatio > 0 {
		threshold = thresholdRatio * 100
		if threshold < 0 {
			threshold = 0
		}
		if threshold > 100 {
			threshold = 100
		}
	}
	switch {
	case percent >= threshold:
		return "danger"
	case percent >= 50:
		return "warning"
	default:
		return "normal"
	}
}

// askToProto converts a pending agent question. skippable is always set:
// the old shape had no omitempty and clients tell explicit false apart
// from absent.
// AskToProto converts a pending agent question to its protobuf representation.
func AskToProto(q tools.AskQuestionRequest) *consolev1.AskQuestionRequest {
	skippable := q.Skippable
	out := &consolev1.AskQuestionRequest{
		RequestId: q.RequestID, Question: q.Question, Skippable: &skippable,
	}
	out.Options = append(out.Options, q.Options...)
	if q.IsMultiSelect {
		out.IsMultiSelect = true
	}
	if q.BatchID != "" {
		out.BatchId = &q.BatchID
	}
	return out
}

// Subagent lifecycle converters. Fields stay flattened under the frame's
// type tag (no nested payload object), matching the old wire. Args re-encode
// from their parsed form (encoding/json sorts map keys), and null args stay
// absent.
func subagentStartToProto(v loop.SubagentStartInfo) *consolev1.SubagentStartEvent {
	out := &consolev1.SubagentStartEvent{
		SubagentId: v.SubagentID, Name: v.Name, Role: v.Role,
		Prompt: v.Prompt,
	}
	if v.Model != "" {
		out.Model = &v.Model
	}
	if v.ParentToolCall != "" {
		out.ParentToolCallId = &v.ParentToolCall
	}
	return out
}

func subagentActivityToProto(v loop.SubagentActivityInfo) *consolev1.SubagentActivityEvent {
	out := &consolev1.SubagentActivityEvent{
		SubagentId: v.SubagentID, TurnIndex: int32(v.TurnIndex), Status: v.Status,
	}
	if v.ToolCallID != "" {
		out.ToolCallId = &v.ToolCallID
	}
	if v.ToolName != "" {
		out.ToolName = &v.ToolName
	}
	if v.Args != nil {
		if raw, err := json.Marshal(v.Args); err == nil && string(raw) != "null" {
			out.Args = raw
		}
	}
	if v.Error != "" {
		out.Error = &v.Error
	}
	return out
}

func subagentEndToProto(v loop.SubagentEndInfo) *consolev1.SubagentEndEvent {
	out := &consolev1.SubagentEndEvent{
		SubagentId: v.SubagentID, Status: v.Status, TotalTurns: int32(v.TotalTurns),
	}
	if v.Summary != "" {
		out.Summary = &v.Summary
	}
	if v.Error != "" {
		out.Error = &v.Error
	}
	return out
}

// WireFrame maps a hub event to its wire event name and JSON body, the shape
// both SSE (`{"type": ...}`) and WT (frame payload bytes) emit. Internal-only
// kinds (token accounting, raw provider deltas) drop; drop=true means emit
// nothing.
func WireFrame(e loop.Event) (string, any, bool) {
	switch e.Kind {
	case loop.EventSessionStart:
		frame := map[string]any{"type": "sessionStart"}
		if !e.StartedAt.IsZero() {
			frame["startedAt"] = e.StartedAt.UTC().Format(time.RFC3339Nano)
			frame["elapsedMs"] = time.Since(e.StartedAt).Milliseconds()
		}
		return "sessionStart", frame, false
	case loop.EventTurnStart:
		frame := map[string]any{"type": "turnStart", "prompt": e.Text}
		if e.UserMessageID != "" {
			frame["userMessageId"] = e.UserMessageID
		}
		if e.Source != "" {
			frame["source"] = e.Source
		}
		if e.SourceProvider != "" {
			frame["sourceProvider"] = e.SourceProvider
		}
		// The full user message rides along so clients that did not send
		// this turn locally (a drain, a steer, a replay after reconnect)
		// paint the bubble with its attachments instead of text only.
		if e.User != nil {
			raw, err := wireProtoMarshal.Marshal(loop.ToProtoMessageUserForWire(*e.User))
			if err != nil {
				return "", nil, true
			}
			frame["userMessage"] = json.RawMessage(raw)
		}
		return "turnStart", frame, false
	case loop.EventModelStreamStart:
		return "modelStreamStart", map[string]any{"type": "modelStreamStart", "turnId": e.Text}, false
	case loop.EventModelStreamPart:
		part, ok := e.Part.(*consolev1.ModelStreamPart)
		if !ok {
			return "", nil, true
		}
		raw, err := wireProtoMarshal.Marshal(part)
		if err != nil {
			return "", nil, true
		}
		return "modelStreamPart", modelStreamPartFrame{Type: "modelStreamPart", Part: json.RawMessage(raw)}, false
	case loop.EventModelStreamEnd:
		var turn any
		if m, ok := e.Message.(loop.AssistantMessage); ok {
			raw, err := wireProtoMarshal.Marshal(loop.AssistantToProto(m))
			if err != nil {
				return "", nil, true
			}
			turn = json.RawMessage(raw)
		}
		return "modelStreamEnd", map[string]any{"type": "modelStreamEnd", "turnId": e.Text, "turn": turn}, false
	case loop.EventToolExecutionStart:
		calls := make([]*consolev1.ToolCall, 0, len(e.Calls))
		for _, c := range e.Calls {
			calls = append(calls, toolCallToProto(c))
		}
		data, err := MarshalProtoList(calls)
		if err != nil {
			return "", nil, true
		}
		return "toolExecutionStart", map[string]any{"type": "toolExecutionStart", "calls": data}, false
	case loop.EventToolExecutionResult:
		if e.Result == nil {
			return "", nil, true
		}
		result := toolResultToProto(*e.Result)
		size := len(result.Content)
		if size > session.InlineResultLimit && e.ResultMessageID != "" {
			result.Content = previewContent(result.Content)
		}
		raw, err := wireProtoMarshal.Marshal(result)
		if err != nil {
			return "", nil, true
		}
		return "toolExecutionResult", map[string]any{
			"type": "toolExecutionResult", "result": json.RawMessage(raw),
			"resultMessageId": e.ResultMessageID, "resultSize": size,
		}, false
	case loop.EventToolExecutionEnd:
		// Every result already went out in its own toolExecutionResult frame;
		// this one only closes the phase. Clients require the key.
		return "toolExecutionEnd", map[string]any{"type": "toolExecutionEnd", "results": []any{}}, false
	case loop.EventTurnEnd:
		return "turnEnd", map[string]any{"type": "turnEnd", "turnId": e.Text}, false
	case loop.EventContextUpdate:
		if e.Context == nil {
			return "", nil, true
		}
		raw, err := wireProtoMarshal.Marshal(SnapshotToProto(*e.Context))
		if err != nil {
			return "", nil, true
		}
		return "contextUpdate", map[string]any{"type": "contextUpdate", "context": json.RawMessage(raw)}, false
	case loop.EventSessionEnd:
		return "sessionEnd", map[string]any{"type": "sessionEnd"}, false
	case loop.EventSessionTitleUpdated:
		return "sessionTitleUpdated", map[string]any{"type": "sessionTitleUpdated", "title": e.Title}, false
	case loop.EventSessionApprovalModeUpdated:
		return "sessionApprovalModeUpdated", map[string]any{
			"type":         "sessionApprovalModeUpdated",
			"approvalMode": e.ApprovalMode,
		}, false
	case loop.EventQueueUpdated:
		data, err := QueuedPromptData(e.Queued)
		if err != nil {
			return "", nil, true
		}
		all := make([]any, 0, len(e.QueuedAll))
		for i := range e.QueuedAll {
			item, err := QueuedPromptData(&e.QueuedAll[i])
			if err != nil {
				return "", nil, true
			}
			all = append(all, item)
		}
		return "queueUpdated", map[string]any{"type": "queueUpdated", "queuedPrompt": data, "queuedPrompts": all, "drained": e.Drained}, false
	case loop.EventAskQuestion:
		if e.Ask == nil {
			return "", nil, true
		}
		raw, err := wireProtoMarshal.Marshal(AskToProto(*e.Ask))
		if err != nil {
			return "", nil, true
		}
		return "askQuestion", map[string]any{"type": "askQuestion", "request": json.RawMessage(raw)}, false
	case loop.EventQuestionResolved:
		return "questionResolved", map[string]any{"type": "questionResolved", "requestId": e.Text}, false
	case loop.EventSubagentStart, loop.EventSubagentActivity, loop.EventSubagentEnd:
		return SubagentFrame(e)
	case loop.EventBackgroundWork:
		work, ok := e.Message.(backgroundsvc.Event)
		if !ok {
			return "", nil, true
		}
		return string(work.Type), map[string]any{
			"type": string(work.Type),
			"work": work.Work,
		}, false
	case loop.EventBackgroundContinue:
		work, _ := e.Message.([]backgroundsvc.Work)
		frame := map[string]any{"type": "backgroundWorkContinue", "message": e.Text, "work": work}
		if len(e.Reports) > 0 {
			frame["reports"] = e.Reports
		}
		return "backgroundWorkContinue", frame, false
	case loop.EventCompaction:
		return "compaction", map[string]any{
			"type":                 "compaction",
			"summary":              e.Text,
			"originalMessageCount": e.OriginalMessageCount,
		}, false
	case loop.EventError:
		raw, err := wireProtoMarshal.Marshal(&consolev1.ErrorPayload{Message: e.Text})
		if err != nil {
			return "", nil, true
		}
		return "error", map[string]any{"type": "error", "error": json.RawMessage(raw)}, false
	default:
		// Internal provider kinds (text/thinking/toolCall/usage/toolResult/
		// turnDone) never reach subscribers; drop defensively.
		return "", nil, true
	}
}

// subagentFrame marshals one subagent lifecycle payload. The old helper
// round-tripped through a map to flatten it; the schema carries the flat
// shape directly, so the map dance is gone.
func SubagentFrame(e loop.Event) (string, any, bool) {
	var msg proto.Message
	switch v := e.Subagent.(type) {
	case loop.SubagentStartInfo:
		msg = subagentStartToProto(v)
	case loop.SubagentActivityInfo:
		msg = subagentActivityToProto(v)
	case loop.SubagentEndInfo:
		msg = subagentEndToProto(v)
	default:
		return "", nil, true
	}
	raw, err := wireProtoMarshal.Marshal(msg)
	if err != nil {
		return "", nil, true
	}
	// Flatten: splice the payload object into the frame envelope alongside
	// the type tag, which is what clients decode.
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(raw, &fields); err != nil {
		return "", nil, true
	}
	fields["type"], _ = json.Marshal(string(e.Kind))
	return string(e.Kind), fields, false
}
