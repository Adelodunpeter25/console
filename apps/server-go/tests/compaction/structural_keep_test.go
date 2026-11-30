// Structural compaction keeps the recent tail the budget asks for, keeps the
// newest highlights, and carries earlier summaries forward.
package tests

import (
	"fmt"
	"strings"
	"testing"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// turn builds one user request answered by one tool call and one reply, each
// roughly chars characters long.
func turn(i, chars int) []any {
	id := fmt.Sprintf("c%d", i)
	return []any{
		loop.UserMessage{Role: loop.RoleUser, Content: fmt.Sprintf("request %d %s", i, strings.Repeat("u", chars))},
		loop.AssistantMessage{Role: loop.RoleAssistant, ID: "a" + id, Content: []any{
			loop.ToolCallPart{Type: "toolCall", Call: tools.ToolCall{ID: id, Name: "read_file", Arguments: jsonRaw(fmt.Sprintf(`{"path":"f%d.go"}`, i))}},
		}, StopReason: loop.StopToolUse},
		loop.ToolResultMessage{Role: loop.RoleToolResult, Results: []tools.ToolResult{{ToolCallID: id, ToolName: "read_file", Content: strings.Repeat("r", chars)}}},
		loop.AssistantMessage{Role: loop.RoleAssistant, ID: "b" + id, Content: []any{loop.TextPart{Type: "text", Text: fmt.Sprintf("answer %d", i)}}, StopReason: loop.StopStop},
	}
}

func manyTurns(n, chars int) []any {
	var h []any
	for i := 0; i < n; i++ {
		h = append(h, turn(i, chars)...)
	}
	return h
}

func TestCompactionKeepsAtLeastTheRecentTokenBudget(t *testing.T) {
	// 60 turns of about 3k tokens each (12k chars per request and result).
	history := manyTurns(60, 6000)
	opts := compaction.Options{KeepRecentTokens: 40000}
	res := compaction.CompactHistory(history, opts)

	if len(res.CompactedMessages) >= len(history) {
		t.Fatalf("expected a compaction, got %d -> %d messages", len(history), len(res.CompactedMessages))
	}
	// Everything after the two summary messages is the kept tail.
	kept := res.CompactedMessages[2:]
	if tokens := compaction.EstimateMessageTokens(kept); tokens < 40000 {
		t.Fatalf("kept tail is only %d tokens; the budget asks for at least 40000", tokens)
	}
	// Not wildly over either: one turn of slack at most.
	if tokens := compaction.EstimateMessageTokens(kept); tokens > 40000+6000 {
		t.Fatalf("kept tail is %d tokens; far over the 40000 budget", tokens)
	}
}

func TestCompactionKeepsToolCallsPairedWithResults(t *testing.T) {
	history := manyTurns(40, 4000)
	res := compaction.CompactHistory(history, compaction.Options{KeepRecentTokens: 30000})
	calls, results := map[string]bool{}, map[string]bool{}
	for _, m := range res.CompactedMessages {
		switch msg := m.(type) {
		case loop.AssistantMessage:
			for _, p := range msg.Content {
				if c, ok := p.(loop.ToolCallPart); ok {
					calls[c.Call.ID] = true
				}
			}
		case loop.ToolResultMessage:
			for _, r := range msg.Results {
				results[r.ToolCallID] = true
			}
		}
	}
	for id := range results {
		if !calls[id] {
			t.Fatalf("tool result %s kept without its call", id)
		}
	}
}

func TestStructuralSummaryKeepsTheNewestHighlights(t *testing.T) {
	history := manyTurns(200, 300)
	summary := compaction.BuildStructuralSummary(history)
	if !strings.Contains(summary, "request 199") {
		t.Fatal("the newest request must survive a long summary")
	}
	if strings.Contains(summary, "request 0 ") {
		t.Fatal("the oldest request is the one that should be dropped when the cap is hit")
	}
	if !strings.Contains(summary, "earlier highlights omitted") {
		t.Fatal("a cut summary must say it was cut")
	}
	if len(summary) > 40000 {
		t.Fatalf("summary is %d chars; it must stay bounded", len(summary))
	}
}

func TestStructuralSummaryCarriesAnEarlierSummaryForward(t *testing.T) {
	earlier := "Prior model work/tool state available.\n<summary>\nDECISION: use the shim, not the real devices\n</summary>"
	history := append([]any{loop.UserMessage{Role: loop.RoleUser, Content: earlier}}, manyTurns(3, 50)...)
	summary := compaction.BuildStructuralSummary(history)
	if !strings.Contains(summary, "DECISION: use the shim, not the real devices") {
		t.Fatalf("an earlier compaction's content must not be lost:\n%s", summary)
	}
	if strings.Contains(summary, "User requested: \"Prior model work") {
		t.Fatal("an earlier summary must not be re-summarized as a user request")
	}
}

func TestOlderThanCutIsWhatCompactionReplaces(t *testing.T) {
	history := manyTurns(60, 6000)
	opts := compaction.Options{KeepRecentTokens: 40000}
	older := compaction.OlderThanCut(history, opts)
	res := compaction.CompactHistory(history, opts)
	if len(older) == 0 {
		t.Fatal("expected discarded messages")
	}
	if want := len(history) - (len(res.CompactedMessages) - 2); len(older) != want {
		t.Fatalf("older = %d messages, want %d (history %d, kept %d)", len(older), want, len(history), len(res.CompactedMessages)-2)
	}
	if compaction.OlderThanCut(history[:3], opts) != nil {
		t.Fatal("a short history discards nothing")
	}
}
