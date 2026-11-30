// LLM compaction summarizes the whole discarded history, in order, carrying the
// running summary into each call.
package tests

import (
	"context"
	"fmt"
	"strings"
	"sync"
	"testing"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/stream"
)

type recordingSummarizer struct {
	mu    sync.Mutex
	calls []string
}

func (r *recordingSummarizer) RunTurn(ctx context.Context, req loop.TurnRequest, s *stream.Stream[loop.Event]) error {
	input := req.Messages[0].(loop.UserMessage).Content
	r.mu.Lock()
	r.calls = append(r.calls, input)
	n := len(r.calls)
	r.mu.Unlock()
	s.Push(loop.Event{Kind: loop.EventText, Text: fmt.Sprintf("SUMMARY-%d", n)})
	s.Complete()
	return nil
}

func TestSplitSummaryChunksCoversEveryLineInOrder(t *testing.T) {
	var lines []string
	for i := 0; i < 50; i++ {
		lines = append(lines, fmt.Sprintf("line-%02d %s", i, strings.Repeat("x", 90)))
	}
	chunks := compaction.SplitSummaryChunks(lines, 1000)
	if len(chunks) < 4 {
		t.Fatalf("expected several chunks, got %d", len(chunks))
	}
	var joined []string
	for _, c := range chunks {
		size := 0
		for _, l := range c {
			size += len(l) + 1
		}
		if size > 1000 {
			t.Fatalf("a chunk is %d chars, over the 1000 budget", size)
		}
		joined = append(joined, c...)
	}
	if len(joined) != len(lines) {
		t.Fatalf("got %d lines back, want %d: nothing may be dropped", len(joined), len(lines))
	}
	for i := range lines {
		if joined[i] != lines[i] {
			t.Fatalf("line %d is out of order", i)
		}
	}
}

func TestSplitSummaryChunksCutsAnOversizedLine(t *testing.T) {
	chunks := compaction.SplitSummaryChunks([]string{strings.Repeat("y", 5000)}, 1000)
	if len(chunks) != 1 || len(chunks[0][0]) > 1000 {
		t.Fatalf("an oversized line must be cut to fit: %d chunks", len(chunks))
	}
}

func TestSummarizeCoversTheNewestPartAndCarriesTheSummaryForward(t *testing.T) {
	// Far more transcript than one call's budget.
	history := manyTurns(400, 2000)
	rec := &recordingSummarizer{}
	got, err := compaction.SummarizeWithProvider(context.Background(), rec, "m", history, "", "")
	if err != nil {
		t.Fatal(err)
	}
	if len(rec.calls) < 2 {
		t.Fatalf("calls = %d; a long history needs more than one", len(rec.calls))
	}
	if !strings.Contains(rec.calls[len(rec.calls)-1], "request 399") {
		t.Fatal("the newest request must reach the summarizer; the old code only sent the oldest 5%")
	}
	if strings.Contains(rec.calls[0], "<summary_so_far>") {
		t.Fatal("the first call has no earlier summary")
	}
	for i := 1; i < len(rec.calls); i++ {
		want := fmt.Sprintf("SUMMARY-%d", i)
		if !strings.Contains(rec.calls[i], "<summary_so_far>\n"+want) {
			t.Fatalf("call %d must carry the running summary %q forward", i+1, want)
		}
	}
	if got != fmt.Sprintf("SUMMARY-%d", len(rec.calls)) {
		t.Fatalf("result = %q, want the last running summary", got)
	}
}

func TestSummarizeUsesOneCallWhenItFits(t *testing.T) {
	rec := &recordingSummarizer{}
	if _, err := compaction.SummarizeWithProvider(context.Background(), rec, "m", manyTurns(3, 50), "", ""); err != nil {
		t.Fatal(err)
	}
	if len(rec.calls) != 1 {
		t.Fatalf("calls = %d, want 1", len(rec.calls))
	}
}

func TestSummarizeKeepsAnEarlierSummaryWhole(t *testing.T) {
	earlier := compaction.SummaryHeader + "KEEP-THIS-DECISION " + strings.Repeat("d", 1500)
	history := append([]any{loop.UserMessage{Role: loop.RoleUser, Content: earlier}}, manyTurns(2, 50)...)
	rec := &recordingSummarizer{}
	if _, err := compaction.SummarizeWithProvider(context.Background(), rec, "m", history, "", ""); err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(rec.calls[0], strings.Repeat("d", 1500)) {
		t.Fatal("an earlier summary must reach the summarizer whole, not cut to a one-line slice")
	}
}
