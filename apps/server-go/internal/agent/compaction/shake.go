// Tool-output shaking: mechanically truncate bloated tool results before
// throwing away whole turns.
package compaction

import (
	"maps"
	"unicode/utf8"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// EmergencyChars is the per-result budget during overflow recovery.
const EmergencyChars = 2000

const shakenMarker = "\n[…tool output shaken for context space…]"

// ShakeConversation truncates oversized tool results outside the
// protected suffix (or everywhere when emergency is set). Short outputs
// pass through untouched, and so do error results outside an emergency. Messages are never mutated in
// place — truncated turns are copied.
func ShakeConversation(history []any, maxChars, protectedFrom int, emergency bool) []any {
	out := make([]any, len(history))
	changed := false
	for i, m := range history {
		results, ok := toolResultsOf(m)
		if !ok || (!emergency && i >= protectedFrom) {
			out[i] = m
			continue
		}
		shaken, truncated := shakeResults(results, maxChars, emergency)
		if !truncated {
			out[i] = m
			continue
		}
		changed = true
		out[i] = loop.ToolResultMessage{Role: loop.RoleToolResult, Results: shaken}
	}
	if !changed {
		return history
	}
	return out
}

func toolResultsOf(m any) ([]tools.ToolResult, bool) {
	switch msg := m.(type) {
	case loop.ToolResultMessage:
		return msg.Results, true
	case *loop.ToolResultMessage:
		if msg != nil {
			return msg.Results, true
		}
	}
	return nil, false
}

func shakeResults(results []tools.ToolResult, maxChars int, emergency bool) ([]tools.ToolResult, bool) {
	out := make([]tools.ToolResult, len(results))
	truncated := false
	for i, r := range results {
		out[i] = r
		// An inline image carries megabytes of base64 that no character
		// ceiling would ever trim, so drop the payload and keep a marker.
		// The image is only useful on the turn that produced it.
		if loop.HasImageParts(r.Content) {
			out[i].Content = loop.StripImagePayloads(r.Content)
			truncated = true
		}
		if r.IsError && !emergency {
			continue
		}
		if content, cut := shakeContent(out[i].Content, maxChars); cut {
			out[i].Content = content
			truncated = true
		}
	}
	if !truncated {
		return nil, false
	}
	return out, true
}

// shakeContent trims a string result, or the text parts of a list result (what
// the code tool returns), to maxChars in total.
func shakeContent(content any, maxChars int) (any, bool) {
	switch v := content.(type) {
	case string:
		return truncateText(v, maxChars)
	case []map[string]any:
		return shakeParts(v, maxChars, func(p map[string]any) map[string]any { return p })
	case []any:
		return shakeParts(v, maxChars, func(p any) map[string]any {
			m, _ := p.(map[string]any)
			return m
		})
	}
	return content, false
}

// shakeParts splits maxChars over the text parts from last to first, passing on
// what a part leaves unused: the code tool's short call list comes last and
// must survive a huge output before it.
func shakeParts[T any](parts []T, maxChars int, asMap func(T) map[string]any) (any, bool) {
	total, left := 0, 0
	for _, p := range parts {
		if text, ok := partText(asMap(p)); ok {
			total += utf8.RuneCountInString(text)
			left++
		}
	}
	if total <= maxChars {
		return parts, false
	}
	out := append([]T(nil), parts...)
	budget := maxChars
	for i := len(parts) - 1; i >= 0; i-- {
		part := asMap(parts[i])
		text, ok := partText(part)
		if !ok {
			continue
		}
		limit := budget / left
		left--
		short, cut := truncateText(text, limit)
		if !cut {
			budget -= utf8.RuneCountInString(text)
			continue
		}
		budget -= limit
		copied := maps.Clone(part)
		copied["text"] = short
		out[i] = any(copied).(T)
	}
	return out, true
}

func partText(part map[string]any) (string, bool) {
	if part["type"] != "text" {
		return "", false
	}
	text, ok := part["text"].(string)
	return text, ok
}

func truncateText(text string, maxChars int) (string, bool) {
	if utf8.RuneCountInString(text) <= maxChars {
		return text, false
	}
	cut := 0
	for count := 0; count < maxChars && cut < len(text); count++ {
		_, size := utf8.DecodeRuneInString(text[cut:])
		cut += size
	}
	return text[:cut] + shakenMarker, true
}

// ProtectedRecentStart returns the earliest message index of the final
// turnCount user turns (0 when fewer exist).
func ProtectedRecentStart(history []any, turnCount int) int {
	if turnCount <= 0 {
		turnCount = 3
	}
	var userIndices []int
	for i, m := range history {
		if isUserMessage(m) {
			userIndices = append(userIndices, i)
		}
	}
	if len(userIndices) > turnCount {
		return userIndices[len(userIndices)-turnCount]
	}
	return 0
}

func isUserMessage(m any) bool {
	switch msg := m.(type) {
	case loop.UserMessage:
		return msg.Role == loop.RoleUser
	case *loop.UserMessage:
		return msg != nil && msg.Role == loop.RoleUser
	}
	return false
}
