package loop

import (
	"bytes"
	"os"
	"path/filepath"
	"testing"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// The shared golden fixture is what a persisted visual tool result looks like
// on the wire. The server must keep producing exactly that shape.
func TestToolResultVisualMatchesGoldenFixture(t *testing.T) {
	path := filepath.Join("..", "..", "..", "..", "..", "proto", "testdata", "message", "toolresult_visual.json")
	fixture, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	spec := json.RawMessage(`{"version":1,"title":"Weekly signups","subtitle":"Last 8 weeks","blocks":[{"type":"chart","kind":"line","title":"Signups by week","xLabel":"Week","yLabel":"Users","series":[{"name":"This quarter","points":[{"x":0,"y":120,"label":"W1"},{"x":1,"y":184,"label":"W2"},{"x":2,"y":164,"label":"W3"}]}]}]}`)
	raw, err := ToProtoBytes(ToolResultMessage{
		Role: RoleToolResult,
		Results: []tools.ToolResult{{
			ToolCallID: "c1",
			ToolName:   "visualize",
			Content:    []map[string]any{{"type": "text", "text": "Rendered visual \"Weekly signups\" (1 chart)."}},
			Visual:     &tools.VisualArtifact{Version: 1, Spec: spec},
		}},
	})
	if err != nil {
		t.Fatal(err)
	}
	var got, want bytes.Buffer
	if err := json.Compact(&got, raw); err != nil {
		t.Fatal(err)
	}
	if err := json.Compact(&want, fixture); err != nil {
		t.Fatal(err)
	}
	if got.String() != want.String() {
		t.Fatalf("wire shape drifted:\n got %s\nwant %s", got.String(), want.String())
	}
}
