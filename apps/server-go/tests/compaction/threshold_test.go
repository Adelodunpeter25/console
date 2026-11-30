package tests

import (
	"strings"
	"testing"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
)

func hist(tokens int) []any {
	return []any{loop.UserMessage{Role: loop.RoleUser, Content: strings.Repeat("a", tokens*4)}}
}

func TestThresholdIs75PercentCappedAt600k(t *testing.T) {
	cases := []struct {
		window, want int
	}{
		{1_000_000, 600_000}, // 75% is 750k; the cap wins
		{300_000, 225_000},
		{256_000, 192_000},
		{200_000, 150_000},
		{800_000, 600_000}, // 75% is exactly the cap
	}
	for _, c := range cases {
		if got := (compaction.Options{}).ThresholdTokens(c.window); got != c.want {
			t.Errorf("window %d: threshold %d, want %d", c.window, got, c.want)
		}
	}
}

func TestShouldCompactUsesTheNewThreshold(t *testing.T) {
	// The estimate adds a small fixed margin, so test just either side of the line.
	if compaction.ShouldCompact(hist(590_000), 1_000_000, compaction.Options{}, "", nil) {
		t.Fatal("590k of 1M must not compact yet")
	}
	if !compaction.ShouldCompact(hist(610_000), 1_000_000, compaction.Options{}, "", nil) {
		t.Fatal("610k of 1M must compact: the old rule waited until 850k")
	}
	if compaction.ShouldCompact(hist(180_000), 256_000, compaction.Options{}, "", nil) {
		t.Fatal("180k of 256k is under 75%")
	}
	if !compaction.ShouldCompact(hist(195_000), 256_000, compaction.Options{}, "", nil) {
		t.Fatal("195k of 256k is over 75%")
	}
}

func TestExplicitThresholdAndRatioStillWin(t *testing.T) {
	if got := (compaction.Options{TokenThreshold: 5}).ThresholdTokens(1_000_000); got != 5 {
		t.Fatalf("an explicit TokenThreshold must be used as given, got %d", got)
	}
	if got := (compaction.Options{MaxThresholdRatio: 0.5}).ThresholdTokens(1_000_000); got != 500_000 {
		t.Fatalf("a custom ratio below the cap applies, got %d", got)
	}
}

func TestThresholdRatioForTheContextRing(t *testing.T) {
	if got := compaction.ThresholdRatioFor(1_000_000); got < 0.59 || got > 0.61 {
		t.Fatalf("a 1M window should show a 60%% line, got %v", got)
	}
	if got := compaction.ThresholdRatioFor(256_000); got < 0.74 || got > 0.76 {
		t.Fatalf("a 256k window should show a 75%% line, got %v", got)
	}
}
