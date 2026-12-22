// Cut-point selection: discard old turns without orphaning tool results
// from their calls or breaking provider role alternation.
package compaction

import (
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
)

// CutPointResult is the first-kept index plus boundary quality.
type CutPointResult struct {
	FirstKeptIndex int
	IsUserBoundary bool
}

// IsToolCallSafe reports whether slicing at candidateIndex keeps every
// toolResult paired with its assistant toolCall.
func IsToolCallSafe(history []any, candidateIndex int) bool {
	if candidateIndex <= 0 || candidateIndex >= len(history) {
		return true
	}
	if isToolResultMessage(history[candidateIndex]) {
		return false
	}
	discarded := make(map[string]bool)
	for i := 0; i < candidateIndex; i++ {
		for _, id := range toolCallIDs(history[i]) {
			discarded[id] = true
		}
	}
	for i := candidateIndex; i < len(history); i++ {
		if results, ok := toolResultsOf(history[i]); ok {
			for _, r := range results {
				if discarded[r.ToolCallID] {
					return false
				}
			}
		}
	}
	return true
}

// FindCutPoint locates the first-kept index preserving at least
// keepRecentTokens while honoring protected recent turns and tool pairing.
func FindCutPoint(history []any, keepRecentTokens, minimumRecentTurns int) CutPointResult {
	if keepRecentTokens <= 0 {
		keepRecentTokens = 40000
	}
	if minimumRecentTurns <= 0 {
		minimumRecentTurns = 3
	}
	if len(history) <= 4 {
		return CutPointResult{FirstKeptIndex: 0, IsUserBoundary: true}
	}
	var userIndices []int
	for i, m := range history {
		if isUserMessage(m) {
			userIndices = append(userIndices, i)
		}
	}
	protectedStart := 0
	if len(userIndices) > minimumRecentTurns {
		protectedStart = userIndices[len(userIndices)-minimumRecentTurns]
	}
	accumulated := 0
	targetIndex := 0
	for i := len(history) - 1; i >= 0; i-- {
		accumulated += EstimateMessageTokens(history[i : i+1])
		if accumulated >= keepRecentTokens {
			targetIndex = i
			break
		}
	}
	if protectedStart > 0 && targetIndex > protectedStart {
		targetIndex = protectedStart
	}
	// Preference 1: the newest safe user turn at or before the target, so at
	// least keepRecentTokens are kept (never cutting into the protected recent
	// turns). When the whole history is smaller than the budget there is no
	// target, and the protected turns are the limit.
	limit := protectedStart
	if targetIndex > 0 {
		limit = targetIndex
	}
	for u := len(userIndices) - 1; u >= 0; u-- {
		idx := userIndices[u]
		if idx > 0 && idx <= limit && IsToolCallSafe(history, idx) {
			return CutPointResult{FirstKeptIndex: idx, IsUserBoundary: true}
		}
	}
	// Preference 2: the target falls inside a long turn, so cut there rather
	// than drop the rest of that turn.
	if accumulated < keepRecentTokens {
		// Everything fits the budget, so trimming tool output is enough.
		return CutPointResult{FirstKeptIndex: 0, IsUserBoundary: true}
	}
	if cut, ok := nextSafeCut(history, max(targetIndex-1, 0)); ok {
		return cut
	}
	// The newest tool result alone exceeds the budget: keep it with its call.
	for i := targetIndex; i > 0; i-- {
		if isAssistantMessage(history[i]) && IsToolCallSafe(history, i) {
			return CutPointResult{FirstKeptIndex: i, IsUserBoundary: false}
		}
	}
	// Preference 3: the newest safe user turn.
	for u := len(userIndices) - 1; u >= 1; u-- {
		idx := userIndices[u]
		if IsToolCallSafe(history, idx) {
			return CutPointResult{FirstKeptIndex: idx, IsUserBoundary: true}
		}
	}
	// Preference 4: single-user-turn sessions — first safe assistant cut.
	for i := targetIndex; i < len(history)-2; i++ {
		if i > protectedStart {
			continue
		}
		if isAssistantMessage(history[i]) && IsToolCallSafe(history, i) {
			return CutPointResult{FirstKeptIndex: i, IsUserBoundary: false}
		}
	}
	return CutPointResult{FirstKeptIndex: 0, IsUserBoundary: true}
}

// nextSafeCut returns the earliest tool-call-safe boundary after current, a
// user turn or an assistant message inside one, so advancing the cut never
// drops more recent work than needed. False when no later safe boundary exists.
func nextSafeCut(history []any, current int) (CutPointResult, bool) {
	for i := current + 1; i < len(history)-1; i++ {
		isUser := isUserMessage(history[i])
		if (isUser || isAssistantMessage(history[i])) && IsToolCallSafe(history, i) {
			return CutPointResult{FirstKeptIndex: i, IsUserBoundary: isUser}, true
		}
	}
	return CutPointResult{}, false
}

func isToolResultMessage(m any) bool {
	switch msg := m.(type) {
	case loop.ToolResultMessage:
		return msg.Role == loop.RoleToolResult
	case *loop.ToolResultMessage:
		return msg != nil && msg.Role == loop.RoleToolResult
	}
	return false
}

func isAssistantMessage(m any) bool {
	switch msg := m.(type) {
	case loop.AssistantMessage:
		return msg.Role == loop.RoleAssistant
	case *loop.AssistantMessage:
		return msg != nil && msg.Role == loop.RoleAssistant
	}
	return false
}

func toolCallIDs(m any) []string {
	var ids []string
	var content []any
	switch msg := m.(type) {
	case loop.AssistantMessage:
		content = msg.Content
	case *loop.AssistantMessage:
		if msg == nil {
			return nil
		}
		content = msg.Content
	default:
		return nil
	}
	for _, part := range content {
		if call, ok := part.(loop.ToolCallPart); ok {
			ids = append(ids, call.Call.ID)
		}
	}
	return ids
}
