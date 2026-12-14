// Usage migration coverage: the trimmed proto reports must match the shared
// golden fixtures, logged-out providers stay JSON null, and validation is
// preserved.
package tests

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/MoeForge/moego/json"

	"google.golang.org/protobuf/encoding/protojson"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

func usageFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "usage", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func strptr(s string) *string   { return &s }
func f64ptr(f float64) *float64 { return &f }
func i64ptr(i int64) *int64     { return &i }

// canonicalReport mirrors usage_report.json: one fully populated limit.
func canonicalReport() *consolev1.UsageReport {
	return &consolev1.UsageReport{
		Provider: "claude", FetchedAt: 1700000000000,
		Limits: []*consolev1.UsageLimit{{
			Id: "session", Label: "Session",
			Scope: &consolev1.UsageScope{
				Provider: "claude", Tier: strptr("pro"), ModelId: strptr("claude-opus-4"),
			},
			Window: &consolev1.UsageWindow{
				Id: "session", Label: "Session",
				ResetsAt: i64ptr(1700003600000), ResetLabel: strptr("resets in 1h"),
			},
			Amount: &consolev1.UsageAmount{
				Used: f64ptr(12.5), Limit: f64ptr(100), Unit: "percent", UsedPercent: f64ptr(12.5), ValueLabel: strptr("12%"),
			},
			Status: strptr("ok"), Tone: "normal",
		}},
	}
}

func TestUsageProtoMatchesFixture(t *testing.T) {
	// NOTE: raw protojson emits ", " separators; the wire goes through
	// Fiber's encoding/json envelope which compacts it. Compact here so
	// the fixture captures true wire bytes.
	raw, err := protojson.Marshal(canonicalReport())
	if err != nil {
		t.Fatal(err)
	}
	if compactJSON(t, raw) != usageFixture(t, "report.json") {
		t.Fatalf("report bytes drifted:\n got %s\nwant %s", compactJSON(t, raw), usageFixture(t, "report.json"))
	}

	// Map encoding preserves nulls and sorts keys, matching the handler.
	entries := map[string]json.RawMessage{
		"codex":       json.RawMessage("null"),
		"claude":      mustMarshal(t, canonicalReport()),
		"antigravity": json.RawMessage("null"),
	}
	encoded, err := json.Marshal(entries)
	if err != nil {
		t.Fatal(err)
	}
	if strings.TrimSpace(string(encoded)) != usageFixture(t, "map.json") {
		t.Fatalf("map bytes drifted:\n got %s\nwant %s", encoded, usageFixture(t, "map.json"))
	}

	// Fixtures stay parseable with unknown-field tolerance.
	var decoded consolev1.UsageReport
	unmarshal := protojson.UnmarshalOptions{DiscardUnknown: true}
	if err := unmarshal.Unmarshal([]byte(usageFixture(t, "report.json")), &decoded); err != nil {
		t.Fatal(err)
	}
	if decoded.GetFetchedAt() != 1700000000000 || len(decoded.GetLimits()) != 1 {
		t.Fatalf("decoded: %+v", &decoded)
	}
}

func TestUsageStatsProtoMatchesFixture(t *testing.T) {
	totals := &consolev1.UsageTotals{
		Runs: 2, Turns: 10, Input: 100, CacheRead: 900, CacheWrite: 50, Output: 40,
		Processed: 1050, HitRate: 85.71428571428571, ColdMisses: 1, MissTurns: 2,
	}
	bucket := func(key string) []*consolev1.UsageBucket {
		return []*consolev1.UsageBucket{{Key: key, Totals: totals, Share: 100}}
	}
	msg := &consolev1.UsageStats{
		Days: 30, From: 1700000000000, To: 1702592000000, Totals: totals,
		Daily:     bucket("2023-11-14"),
		Models:    bucket("claude/claude-sonnet-5-5"),
		Providers: bucket("claude"),
		Sessions:  bucket("2279918a-ce1c-da2c-6da1-57e48a684fa1"),
	}
	raw, err := protojson.Marshal(msg)
	if err != nil {
		t.Fatal(err)
	}
	if compactJSON(t, raw) != usageFixture(t, "stats.json") {
		t.Fatalf("stats bytes drifted:\n got %s\nwant %s", compactJSON(t, raw), usageFixture(t, "stats.json"))
	}
	var decoded consolev1.UsageStats
	if err := (protojson.UnmarshalOptions{DiscardUnknown: true}).Unmarshal([]byte(usageFixture(t, "stats.json")), &decoded); err != nil {
		t.Fatal(err)
	}
	if decoded.GetTotals().GetProcessed() != 1050 || len(decoded.GetModels()) != 1 {
		t.Fatalf("decoded: %+v", &decoded)
	}
}

func mustMarshal(t *testing.T, msg *consolev1.UsageReport) json.RawMessage {
	t.Helper()
	raw, err := protojson.Marshal(msg)
	if err != nil {
		t.Fatal(err)
	}
	return raw
}

func compactJSON(t *testing.T, raw []byte) string {
	t.Helper()
	var buf bytes.Buffer
	if err := json.Compact(&buf, raw); err != nil {
		t.Fatal(err)
	}
	return buf.String()
}

// loggedOutEnv points every provider credential lookup at missing files so
// fetches fail closed with nil reports and no network traffic.
func loggedOutEnv(t *testing.T) {
	t.Helper()
	dir := t.TempDir()
	t.Setenv("CODEX_CREDENTIALS_PATH", filepath.Join(dir, "missing.json"))
	t.Setenv("OPENAI_CODEX_OAUTH_TOKEN", "")
	t.Setenv("CLAUDE_CREDENTIALS_PATH", filepath.Join(dir, "missing.json"))
	t.Setenv("CLAUDE_OAUTH_TOKEN", "")
	t.Setenv("ANTHROPIC_OAUTH_TOKEN", "")
	t.Setenv("ANTIGRAVITY_CREDENTIALS_PATH", filepath.Join(dir, "missing.json"))
	// OpenCode Go reads a pasted key, not an OAuth session. Both sources have
	// to be cut off or the fetcher would reach the real endpoint.
	t.Setenv("OPENCODE_API_KEY", "")
	t.Setenv("CONSOLE_PROVIDER_KEYS_PATH", filepath.Join(dir, "missing-provider-keys.json"))
}
