// Follow-up suggestions: after a run settles cleanly, a smol model proposes
// next prompts and they are pushed over the notification stream (the run
// hub is already closed by then).
package run

import (
	"context"
	"fmt"
	"log/slog"
	"slices"
	"strings"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/roles"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/suggestions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
)

const (
	suggestionTimeout    = 15 * time.Second
	maxSuggestionTurns   = 3
	maxToolDigestEntries = 8
	// suggestionPrompts is how many user rows to read back: maxSuggestionTurns
	// plus room for the wake-ups between them, which are skipped.
	suggestionPrompts = 4 * maxSuggestionTurns
)

// SuggestionsNotification carries the chips for one chat.
func SuggestionsNotification(sessionID string, items []string) *consolev1.NotificationEvent {
	return &consolev1.NotificationEvent{
		Type: "notification", Kind: "suggestions", SessionId: sessionID, Items: items,
	}
}

// startSuggestions generates suggestions off the critical path. It is a
// no-op unless a smol role is configured: unlike titles there is no
// fallback to the chat model, since this would cost a model call per run.
func (s *Service) startSuggestions(sessionID, providerID, modelID string, pins *accountPins) {
	if header, err := s.sessions.Header(sessionID); err != nil || header == nil || header.Temporary {
		return
	}
	ref := s.roleRef(roles.Smol)
	if !roles.HasConfiguredRole(map[string]string{roles.Smol: ref}, roles.Smol) || s.notifier() == nil {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), suggestionTimeout)
	s.mu.Lock()
	if prev := s.suggestCancel[sessionID]; prev != nil {
		prev()
	}
	if s.suggestCancel == nil {
		s.suggestCancel = map[string]context.CancelFunc{}
	}
	s.suggestCancel[sessionID] = cancel
	s.mu.Unlock()

	go func() {
		defer crashreport.Recover()
		defer cancel()
		items := s.generateSuggestions(ctx, sessionID, providerID, modelID, ref, pins)
		s.mu.Lock()
		_, busy := s.active[sessionID]
		current := ctx.Err() == nil
		if current {
			delete(s.suggestCancel, sessionID)
		}
		s.mu.Unlock()
		if len(items) == 0 || busy || !current {
			return
		}
		// Stored before the push so a client that reconnects between the two
		// still finds them.
		if err := s.sessions.SaveSessionSuggestions(sessionID, items); err != nil {
			slog.Warn("run: save suggestions failed", "session", sessionID, "error", err)
		}
		if bus := s.notifier(); bus != nil {
			bus.Push(SuggestionsNotification(sessionID, items))
		}
	}()
}

// cancelSuggestions drops any in-flight generation and the stored set for
// the session; a new run makes both stale.
func (s *Service) cancelSuggestions(sessionID string) {
	if err := s.sessions.ClearSessionSuggestions(sessionID); err != nil {
		slog.Warn("run: clear suggestions failed", "session", sessionID, "error", err)
	}
	s.mu.Lock()
	cancel := s.suggestCancel[sessionID]
	delete(s.suggestCancel, sessionID)
	s.mu.Unlock()
	if cancel != nil {
		cancel()
	}
}

func (s *Service) generateSuggestions(ctx context.Context, sessionID, providerID, modelID, ref string, pins *accountPins) []string {
	splits, err := s.sessions.LoadSplit(sessionID, session.SplitQuery{RecentPrompts: suggestionPrompts})
	if err != nil {
		return nil
	}
	history, _ := decodeSplits(splits)
	in, ok := suggestionInput(history)
	if !ok {
		return nil
	}
	model := roles.ResolveRoleModel(roles.Smol, s.resolveModel(ctx, providerID, modelID), ref)
	provider, err := s.Lookup(model.Provider)
	if err != nil {
		return nil
	}
	thinking := minimalThinkingLevel(model.ThinkingLevels)
	return suggestions.Generate(ctx, provider, model.ID, thinking, in, pins.forProvider(model.Provider))
}

func minimalThinkingLevel(supported []string) string {
	for _, candidate := range []string{"none", "off", "minimal", "low"} {
		if slices.Contains(supported, candidate) {
			return candidate
		}
	}
	return ""
}

// suggestionInput distills the last few exchanges, plus tool targets and
// outcomes from the latest turn.
func suggestionInput(history []any) (suggestions.Input, bool) {
	var userIndices []int
	for i, msg := range history {
		if u, ok := msg.(loop.UserMessage); ok && !u.Synthetic {
			userIndices = append(userIndices, i)
		}
	}
	if len(userIndices) == 0 {
		return suggestions.Input{}, false
	}
	start := 0
	if len(userIndices) > maxSuggestionTurns {
		start = len(userIndices) - maxSuggestionTurns
	}
	recent := userIndices[start:]

	var turns []suggestions.Turn
	for idx, uPos := range recent {
		end := len(history)
		if idx+1 < len(recent) {
			end = recent[idx+1]
		}
		isLatest := idx == len(recent)-1
		userLimit := 300
		if isLatest {
			userLimit = 600
		}
		userText := truncateRunes(history[uPos].(loop.UserMessage).Content, userLimit)
		var finalAssistant string
		for _, msg := range history[uPos+1 : end] {
			if assistant, ok := msg.(loop.AssistantMessage); ok {
				if text := assistantText(assistant); text != "" {
					finalAssistant = text
				}
			}
		}
		if isLatest && strings.TrimSpace(finalAssistant) == "" {
			return suggestions.Input{}, false
		}
		assistantText := truncateRunes(finalAssistant, 300)
		if isLatest {
			// Head+tail: a closing offer or question (often the most suggestible
			// line) sits at the end of long replies, where head-only truncation drops it.
			assistantText = truncateHeadTail(finalAssistant, 400, 600)
		}
		turns = append(turns, suggestions.Turn{
			UserText:      userText,
			AssistantText: assistantText,
		})
	}

	lastUser := recent[len(recent)-1]
	return suggestions.Input{
		Turns:      turns,
		ToolDigest: buildToolDigest(history[lastUser+1:]),
	}, true
}

func buildToolDigest(msgs []any) string {
	type callInfo struct {
		name, target string
		failed       bool
	}
	byID := map[string]int{}
	var calls []callInfo
	for _, msg := range msgs {
		assistant, ok := msg.(loop.AssistantMessage)
		if !ok {
			for _, res := range toolResultsOf(msg) {
				idx, seen := byID[res.ToolCallID]
				if !seen {
					continue
				}
				calls[idx].failed = res.IsError
				if !res.IsError {
					// A successful retry supersedes an earlier failed attempt on the
					// same tool+target, so clear the failure it recovered from.
					target := calls[idx].name + "\x00" + calls[idx].target
					for i := range calls {
						if calls[i].failed && calls[i].name+"\x00"+calls[i].target == target {
							calls[i].failed = false
						}
					}
				}
			}
			continue
		}
		for _, part := range assistant.Content {
			call, ok := part.(loop.ToolCallPart)
			if !ok {
				continue
			}
			byID[call.Call.ID] = len(calls)
			calls = append(calls, callInfo{name: call.Call.Name, target: toolCallTarget(call.Call.Arguments)})
		}
	}

	var entries []string
	for i, c := range calls {
		if i >= maxToolDigestEntries {
			break
		}
		entry := c.name
		if c.target != "" {
			entry += "(" + c.target + ")"
		}
		if c.failed {
			entry += " (failed)"
		}
		entries = append(entries, entry)
	}
	if extra := len(calls) - len(entries); extra > 0 {
		entries = append(entries, fmt.Sprintf("+%d more", extra))
	}
	return strings.Join(entries, ", ")
}

func toolResultsOf(msg any) []tools.ToolResult {
	switch tr := msg.(type) {
	case loop.ToolResultMessage:
		return tr.Results
	case *loop.ToolResultMessage:
		if tr == nil {
			return nil
		}
		return tr.Results
	default:
		return nil
	}
}
func toolCallTarget(raw json.RawMessage) string {
	if len(raw) == 0 {
		return ""
	}
	var args map[string]any
	if err := json.Unmarshal(raw, &args); err != nil {
		return ""
	}
	for _, key := range []string{"path", "file_path", "command", "pattern", "query", "url"} {
		if val, ok := args[key].(string); ok && strings.TrimSpace(val) != "" {
			return truncateRunes(strings.Join(strings.Fields(val), " "), 48)
		}
	}
	return ""
}

func truncateHeadTail(s string, head, tail int) string {
	s = strings.TrimSpace(s)
	runes := []rune(s)
	if len(runes) <= head+tail {
		return s
	}
	return strings.TrimSpace(string(runes[:head])) + " ...[middle omitted]... " + strings.TrimSpace(string(runes[len(runes)-tail:]))
}

func truncateRunes(s string, limit int) string {
	s = strings.TrimSpace(s)
	runes := []rune(s)
	if len(runes) <= limit {
		return s
	}
	return strings.TrimSpace(string(runes[:limit])) + "..."
}
