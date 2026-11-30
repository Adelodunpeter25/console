package tests

import (
	"strings"
	"testing"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
)

func bigHistory(chars int) []any {
	return []any{loop.UserMessage{Role: loop.RoleUser, Content: strings.Repeat("a", chars)}}
}

func TestMaxPromptTokensCapsTheRatioRuleOnLargeWindows(t *testing.T) {
	const window = 1_000_000
	// About 700k tokens: under the 85% ratio line (850k), over a 600k cap.
	history := bigHistory(700_000 * 4)

	if compaction.ShouldCompact(history, window, compaction.Options{}, "", nil) {
		t.Fatal("without a cap the ratio rule should not fire at 700k of 1M")
	}
	if !compaction.ShouldCompact(history, window, compaction.Options{MaxPromptTokens: 600_000}, "", nil) {
		t.Fatal("a 600k cap must fire at 700k")
	}
}

func TestMaxPromptTokensNeverRaisesTheLimit(t *testing.T) {
	// 100k-token window: the ratio line is 85k, so a 600k cap must not delay it.
	history := bigHistory(90_000 * 4)
	if !compaction.ShouldCompact(history, 100_000, compaction.Options{MaxPromptTokens: 600_000}, "", nil) {
		t.Fatal("the cap only lowers the trigger; the ratio rule still applies on small windows")
	}
}

func TestMaxPromptTokensLeavesSmallSessionsAlone(t *testing.T) {
	if compaction.ShouldCompact(bigHistory(300_000*4), 1_000_000, compaction.Options{MaxPromptTokens: 600_000}, "", nil) {
		t.Fatal("a 300k session must not compact under a 600k cap")
	}
}
