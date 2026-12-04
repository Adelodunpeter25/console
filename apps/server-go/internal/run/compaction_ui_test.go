package run

import (
	"context"
	"strings"
	"testing"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func TestContextUsageReflectsCompactedHistory(t *testing.T) {
	svc, id := persistFixture(t)
	big := strings.Repeat("x", 400_000) // ~100k tokens
	for _, m := range []loop.UserMessage{
		{Role: loop.RoleUser, Content: big},
		{Role: loop.RoleUser, Content: "recent"},
	} {
		if err := svc.sessions.AppendMessage(id, userMessageRecord(m)); err != nil {
			t.Fatal(err)
		}
	}

	before, err := svc.ContextUsage(context.Background(), id)
	if err != nil {
		t.Fatal(err)
	}
	if before.UsedTokens < 90_000 {
		t.Fatalf("expected uncompacted usage >= 90k, got %d", before.UsedTokens)
	}

	history, err := svc.LoadHistory(id)
	if err != nil {
		t.Fatal(err)
	}
	cp := svc.checkpoint(id)
	cp.Set(history, []any{
		loop.UserMessage{Role: loop.RoleUser, Content: "short summary"},
		loop.UserMessage{Role: loop.RoleUser, Content: "recent"},
	})
	svc.persistCheckpoint(id, cp)
	svc.invalidateContextCache(id)

	after, err := svc.ContextUsage(context.Background(), id)
	if err != nil {
		t.Fatal(err)
	}
	if after.UsedTokens >= before.UsedTokens/2 {
		t.Fatalf("expected compacted ContextUsage to drop sharply: before=%d after=%d", before.UsedTokens, after.UsedTokens)
	}
}

func TestCompactionMarkerHiddenFromModelButShownInTranscript(t *testing.T) {
	svc, id := persistFixture(t)
	label := formatCompactionLabel(650_000, 48_000)
	if label != "Context compacted · 650k → 48k tokens" {
		t.Fatalf("unexpected label: %q", label)
	}

	for _, m := range []loop.UserMessage{
		{Role: loop.RoleUser, Content: "hello"},
		{Role: loop.RoleUser, Synthetic: true, Source: "compaction", WakeLabel: label},
	} {
		if err := svc.sessions.AppendMessage(id, userMessageRecord(m)); err != nil {
			t.Fatal(err)
		}
	}

	history, err := svc.LoadHistory(id)
	if err != nil {
		t.Fatal(err)
	}
	if len(history) != 1 {
		t.Fatalf("model history must exclude compaction marker, got %d messages", len(history))
	}

	turns, err := svc.sessions.LoadTurns(id, 0, 0, false)
	if err != nil {
		t.Fatal(err)
	}
	if len(turns.Turns) != 2 {
		t.Fatalf("expected 2 transcript turns (user + compaction divider), got %d", len(turns.Turns))
	}
	if turns.Turns[1].GetWakeLabel() != label {
		t.Fatalf("expected divider label %q, got %q", label, turns.Turns[1].GetWakeLabel())
	}
}

func TestWireSerializesCompactionEvent(t *testing.T) {
	name, payload, drop := WireFrame(loop.Event{
		Kind:                 loop.EventCompaction,
		Text:                 "Context compacted · 650k → 48k tokens",
		OriginalMessageCount: 120,
	})
	if drop || name != "compaction" {
		t.Fatalf("unexpected wire event: name=%q drop=%v", name, drop)
	}
	m, ok := payload.(map[string]any)
	if !ok || m["summary"] != "Context compacted · 650k → 48k tokens" || m["originalMessageCount"] != 120 {
		t.Fatalf("unexpected payload: %#v", payload)
	}
	_ = types.Model{}
	_ = tools.Definition{}
}
