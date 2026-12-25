// Stored-history decoding: session DB rows back into loop messages.
// Stored bytes are the canonical proto shape (see agent/loop ToProtoBytes);
// each row decodes through the loop boundary converters, and unparseable
// rows are skipped, matching the old role-probe leniency.
package run

import (
	"errors"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

const interruptedToolText = "Tool execution was interrupted (server stopped or restarted)."

func isCompactionMarker(m any) bool {
	switch u := m.(type) {
	case loop.UserMessage:
		return u.Synthetic && u.Source == "compaction"
	case *loop.UserMessage:
		return u != nil && u.Synthetic && u.Source == "compaction"
	}
	return false
}

// historyImages says whether LoadHistory reads image files. Only a request that
// sends them to a model needs the bytes.
type historyImages bool

const (
	withImages    historyImages = true
	withoutImages historyImages = false
)

// LoadHistory reads session history directly through the split storage path,
// bypassing monolithic JSON reassembly and redundant base64 conversions. A
// compacted session is read from its summary on: the history then starts with a
// compaction.Resumed, which the checkpoint swaps for the summary.
func (s *Service) LoadHistory(sessionID string, images historyImages) ([]any, error) {
	cp := s.checkpoint(sessionID)
	if head, ok := cp.Resume(); ok {
		splits, err := s.sessions.LoadSplit(sessionID, session.SplitQuery{AfterID: head.ThroughID, Images: bool(images)})
		if err != nil && !errors.Is(err, session.ErrMessageGone) {
			return nil, err
		}
		tail, _ := decodeSplits(splits)
		orphan := false
		if len(tail) > 0 {
			_, orphan = asToolResult(tail[0])
		}
		if err == nil && !orphan {
			return s.healHistory(sessionID, append([]any{head}, tail...), splits), nil
		}
	}
	splits, err := s.sessions.LoadSplit(sessionID, session.SplitQuery{Images: bool(images)})
	if err != nil {
		return nil, err
	}
	stored, ids := decodeSplits(splits)
	history := s.healHistory(sessionID, stored, splits)
	s.rememberResume(sessionID, cp, history, stored, ids)
	return history, nil
}

// decodeSplits returns the messages a model may see and the id each is stored
// under.
func decodeSplits(splits []session.StoredSplit) (messages []any, ids []string) {
	messages, ids = make([]any, 0, len(splits)), make([]string, 0, len(splits))
	for _, row := range splits {
		if row.Skeleton == "" {
			continue
		}
		if msg, err := loop.MessageFromSplit([]byte(row.Skeleton), row.Parts); err == nil && !isCompactionMarker(msg) {
			messages, ids = append(messages, msg), append(ids, row.ID)
		}
	}
	return messages, ids
}

// rememberResume notes which stored message the checkpoint reaches, so the next
// load can start after it. Done on a whole load, where the checkpoint has just
// been checked against every message.
func (s *Service) rememberResume(sessionID string, cp *compaction.Checkpoint, history, stored []any, ids []string) {
	covered := cp.Covered(history)
	through, row := "", 0
	for _, msg := range history[:covered] {
		if _, isResult := asToolResult(msg); isResult {
			if row == len(stored) {
				return
			}
			if _, isStored := asToolResult(stored[row]); !isStored {
				through = "" // only healing added it, so it has no row to start after
				continue
			}
		}
		through = ids[row]
		row++
	}
	if through == "" {
		return
	}
	head, ok := cp.SetResume(through, history[:covered], countUserMessages(history[:covered]))
	if !ok {
		return
	}
	raw, err := json.Marshal(head)
	if err != nil {
		return
	}
	_, signature, _, _ := cp.Snapshot()
	if err := s.sessions.SaveCompactionResume(sessionID, signature, string(raw)); err != nil {
		slog.Warn("save compaction resume failed", "session", sessionID, "error", err)
	}
}

// healHistory gives every tool call a result. The stored chat is left as it is,
// except that a call the server stopped in the middle of, when nothing follows
// it, gets its missing result saved: ids and times of the rest must not move,
// because file changes and clients refer to them.
func (s *Service) healHistory(sessionID string, history []any, splits []session.StoredSplit) []any {
	healed, changed := HealHistoryMessages(history)
	if !changed || len(splits) == 0 || s.IsActive(sessionID) {
		return healed
	}
	result, ok := asToolResult(healed[len(healed)-1])
	if _, stored := asToolResult(history[len(history)-1]); !ok || stored {
		return healed
	}
	raw, err := loop.ToProtoBytes(result)
	if err != nil {
		return healed
	}
	msg := types.AgentMessage{ID: "msg_" + randomHex(16), Role: string(loop.RoleToolResult), Data: raw}
	if err := s.sessions.AppendInterruptedResult(sessionID, splits[len(splits)-1].ID, msg); err != nil {
		slog.Warn("heal history: saving the interrupted result failed", "session", sessionID, "error", err)
	}
	return healed
}

// stripLegacyModelNotice removes the old "<context>\nModel: ..." block that
// the harness injected into user history. It is provider-facing text that
// shifts with the model, so keeping it in stored history poisons the cache.
func stripLegacyModelNotice(content string) (string, bool) {
	const prefix = "<context>\n"
	if !strings.HasPrefix(content, prefix) {
		return content, false
	}
	rest := content[len(prefix):]
	i := strings.Index(rest, "\n</context>\n\n")
	if i < 0 {
		return content, false
	}
	if !strings.HasPrefix(rest[:i], "Model: ") {
		return content, false
	}
	return rest[i+len("\n</context>\n\n"):], true
}

// HealHistoryMessages inspects decoded history and ensures every assistant message
// that contains tool calls is immediately followed by a tool-result message covering
// all of its calls. Any missing results are filled with interrupted error results.
func HealHistoryMessages(history []any) ([]any, bool) {
	out := make([]any, 0, len(history))
	changed := false
	for i := 0; i < len(history); i++ {
		msg := history[i]
		switch u := msg.(type) {
		case loop.UserMessage:
			if content, changed := stripLegacyModelNotice(u.Content); changed {
				u.Content = content
				msg = u
			}
		case *loop.UserMessage:
			if u != nil {
				if content, changed := stripLegacyModelNotice(u.Content); changed {
					copy := *u
					copy.Content = content
					msg = &copy
				}
			}
		}
		out = append(out, msg)

		asst, ok := asAssistant(msg)
		if !ok {
			continue
		}
		calls := assistantToolCalls(asst)
		if len(calls) == 0 {
			continue
		}

		if i+1 < len(history) {
			if toolRes, ok := asToolResult(history[i+1]); ok {
				answered := map[string]bool{}
				for _, r := range toolRes.Results {
					answered[r.ToolCallID] = true
				}
				var missing []tools.ToolResult
				for _, c := range calls {
					if !answered[c.ID] {
						missing = append(missing, tools.ToolResult{
							ToolCallID: c.ID,
							ToolName:   c.Name,
							Content:    interruptedToolText,
							IsError:    true,
						})
					}
				}
				if len(missing) > 0 {
					changed = true
					toolRes.Results = append(toolRes.Results, missing...)
					history[i+1] = toolRes
				}
				continue
			}
		}

		changed = true
		resMsg := loop.ToolResultMessage{
			Role:    loop.RoleToolResult,
			Results: make([]tools.ToolResult, 0, len(calls)),
		}
		for _, c := range calls {
			resMsg.Results = append(resMsg.Results, tools.ToolResult{
				ToolCallID: c.ID,
				ToolName:   c.Name,
				Content:    interruptedToolText,
				IsError:    true,
			})
		}
		out = append(out, resMsg)
	}
	return out, changed
}

func asAssistant(msg any) (loop.AssistantMessage, bool) {
	switch m := msg.(type) {
	case loop.AssistantMessage:
		return m, true
	case *loop.AssistantMessage:
		if m != nil {
			return *m, true
		}
	}
	return loop.AssistantMessage{}, false
}

func asToolResult(msg any) (loop.ToolResultMessage, bool) {
	switch m := msg.(type) {
	case loop.ToolResultMessage:
		return m, true
	case *loop.ToolResultMessage:
		if m != nil {
			return *m, true
		}
	}
	return loop.ToolResultMessage{}, false
}

func assistantToolCalls(asst loop.AssistantMessage) []tools.ToolCall {
	var calls []tools.ToolCall
	for _, p := range asst.Content {
		if tc, ok := p.(loop.ToolCallPart); ok {
			calls = append(calls, tc.Call)
		}
	}
	return calls
}

// decodeAssistantText extracts concatenated non-blank text parts from a
// stored assistant message (for done-banner previews).
func decodeAssistantText(raw json.RawMessage) (string, bool) {
	msg, err := loop.MessageFromProtoBytes(raw)
	if err != nil {
		return "", false
	}
	assistant, ok := msg.(loop.AssistantMessage)
	if !ok {
		return "", false
	}
	text := assistantText(assistant)
	if text == "" {
		return "", false
	}
	return text, true
}

func assistantText(assistant loop.AssistantMessage) string {
	var parts []string
	for _, part := range assistant.Content {
		if text, ok := part.(loop.TextPart); ok && strings.TrimSpace(text.Text) != "" {
			parts = append(parts, text.Text)
		}
	}
	if len(parts) == 0 {
		return ""
	}
	return strings.Join(parts, " ")
}
