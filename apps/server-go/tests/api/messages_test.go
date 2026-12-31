// Messages migration coverage: loop structs round-trip through the
// canonical proto bytes, which must match the shared golden fixtures.
package tests

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/MoeForge/moego/json"

	"google.golang.org/protobuf/encoding/protojson"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

func messageFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "message", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func TestMessageProtoMatchesFixtures(t *testing.T) {
	user := loop.UserMessage{
		Role: loop.RoleUser, Content: "Hello",
		ContextFiles: []string{"/a.ts"},
		Attachments:  []loop.ImageAttachment{{Data: "QUJD", MimeType: "image/png"}},
		Source:       "Message from PR plan overview", SourceProvider: "claude",
		SourceSessionID: "s1", SourceServerID: "srv1",
		Reports:      []loop.WakeReport{{SessionID: "c1", Title: "Fix login", State: "finished"}},
		PromptUpdate: "Updated system prompt section \"repo-rules\"",
	}
	rs := 3
	assistant := loop.AssistantMessage{
		Role: loop.RoleAssistant, ID: "m1", StopReason: loop.StopStop,
		Usage: &loop.TurnUsage{
			Input: 10, CacheRead: 200, CacheWrite: 5, Output: 7, ReasoningTokens: &rs,
			TotalTokens: 222, CacheStatus: loop.CacheHit,
		},
		Content: []any{
			loop.TextPart{Type: "text", Text: "Hi", ThoughtSignature: "sig"},
			loop.ThinkingPart{Type: "thinking", Text: "hmm"},
			loop.ToolCallPart{Type: "toolCall", Call: tools.ToolCall{
				ID: "c1", Name: "read_file", Arguments: json.RawMessage(`{"path":"/a"}`),
			}},
		},
	}
	results := loop.ToolResultMessage{
		Role: loop.RoleToolResult,
		Results: []tools.ToolResult{{
			ToolCallID: "c1", ToolName: "read", Content: map[string]any{"ok": true},
		}},
	}

	cases := map[string]any{
		"user.json":       user,
		"assistant.json":  assistant,
		"toolresult.json": results,
	}
	for name, msg := range cases {
		raw, err := loop.ToProtoBytes(msg)
		if err != nil {
			t.Fatal(err)
		}
		if compactJSON(t, raw) != messageFixture(t, name) {
			t.Fatalf("%s drifted:\n got %s\nwant %s", name, compactJSON(t, raw), messageFixture(t, name))
		}
		// Round trip back to loop structs for replay.
		back, err := loop.MessageFromProtoBytes([]byte(messageFixture(t, name)))
		if err != nil {
			t.Fatal(err)
		}
		switch v := back.(type) {
		case loop.UserMessage:
			if v.Content != "Hello" || len(v.Attachments) != 1 || v.SourceProvider != "claude" {
				t.Fatalf("user round trip: %+v", v)
			}
		case loop.AssistantMessage:
			if v.ID != "m1" || len(v.Content) != 3 {
				t.Fatalf("assistant round trip: %+v", v)
			}
		case loop.ToolResultMessage:
			if len(v.Results) != 1 || v.Results[0].ToolCallID != "c1" {
				t.Fatalf("results round trip: %+v", v)
			}
		default:
			t.Fatalf("unexpected type %T", back)
		}
	}

	// Fixtures stay parseable with unknown-field tolerance.
	var decoded consolev1.AgentMessage
	unmarshal := protojson.UnmarshalOptions{DiscardUnknown: true}
	if err := unmarshal.Unmarshal([]byte(messageFixture(t, "user.json")), &decoded); err != nil {
		t.Fatal(err)
	}
	wrapped, ok := decoded.GetMessage().(*consolev1.AgentMessage_User)
	if !ok || wrapped.User.GetContent() != "Hello" {
		t.Fatalf("decoded: %+v", &decoded)
	}
}

// An MCP App tool result carries its view marker next to the text content;
// the marker must keep the shared fixture's shape and survive replay.
func TestMcpAppToolResultProtoMatchesFixture(t *testing.T) {
	msg := loop.ToolResultMessage{
		Role: loop.RoleToolResult,
		Results: []tools.ToolResult{{
			ToolCallID: "c1", ToolName: "mcp__weather__get_forecast",
			Content: []map[string]any{{"type": "text", "text": "Sunny, 24C"}},
			McpApp: &tools.McpAppArtifact{
				ServerID: "weather", Tool: "get_forecast", ResourceURI: "ui://weather/forecast",
				Input:  json.RawMessage(`{"city":"Lagos"}`),
				Result: json.RawMessage(`{"content":[{"type":"text","text":"Sunny, 24C"}],"structuredContent":{"tempC":24}}`),
			},
		}},
	}
	raw, err := loop.ToProtoBytes(msg)
	if err != nil {
		t.Fatal(err)
	}
	if got, want := compactJSON(t, raw), messageFixture(t, "toolresult_mcp_app.json"); got != want {
		t.Fatalf("toolresult_mcp_app.json drifted:\n got %s\nwant %s", got, want)
	}
	back, err := loop.MessageFromProtoBytes([]byte(messageFixture(t, "toolresult_mcp_app.json")))
	if err != nil {
		t.Fatal(err)
	}
	results, ok := back.(loop.ToolResultMessage)
	if !ok || len(results.Results) != 1 || results.Results[0].McpApp == nil {
		t.Fatalf("mcp app round trip: %+v", back)
	}
	app := results.Results[0].McpApp
	if app.ServerID != "weather" || app.Tool != "get_forecast" || app.ResourceURI != "ui://weather/forecast" || string(app.Input) != `{"city":"Lagos"}` {
		t.Fatalf("mcp app round trip: %+v", app)
	}
}
