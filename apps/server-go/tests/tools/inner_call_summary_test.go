package tests

import (
	"strings"
	"testing"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

func TestInnerCallSummary(t *testing.T) {
	cases := []struct {
		name  string
		input map[string]any
		want  string
	}{
		{"bash", map[string]any{"command": "rm -f a.ts"}, "shell [command=rm -f a.ts]"},
		{"editFile", map[string]any{"oldString": "a\n  b", "path": "x.go", "edits": []any{1}}, "edit [path=x.go, oldString=a b]"},
		{"write_file", map[string]any{"path": "y.go", "content": "z"}, "write [path=y.go, content=z]"},
		{"readFile", map[string]any{"path": "y.go", "startLine": float64(3), "raw": true}, "read [path=y.go, raw=true, startLine=3]"},
		{"render", map[string]any{"html": "<html>big</html>", "title": "Chart", "height": float64(400)}, "visualise [title=Chart, height=400]"},
		{"preview", map[string]any{"path": "a.html", "appearance": "dark", "click": map[string]any{"text": "x"}}, "visualise preview [path=a.html, appearance=dark]"},
		{"console.sessions.list", map[string]any{"cwd": "/tmp"}, "console.sessions.list [cwd=/tmp]"},
		{"browser.open", map[string]any{"url": "https://x.dev"}, "browser.open [url=https://x.dev]"},
		{"mcp__figma__get_frame", map[string]any{}, "mcp__figma__get_frame"},
	}
	for _, c := range cases {
		if got := tools.InnerCallSummary(c.name, c.input); got != c.want {
			t.Errorf("%s: got %q, want %q", c.name, got, c.want)
		}
	}
}

func TestInnerCallSummaryTruncates(t *testing.T) {
	got := tools.InnerCallSummary("bash", map[string]any{"command": strings.Repeat("x", 200)})
	if len([]rune(got)) > 80 {
		t.Errorf("row not truncated: %d runes", len([]rune(got)))
	}
}
