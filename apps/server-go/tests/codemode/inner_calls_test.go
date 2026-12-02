package tests

import (
	"context"
	"testing"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/codemode"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

type stubCaller struct{}

func (stubCaller) Registry() *tools.Registry { return tools.NewRegistry() }

func (stubCaller) Execute(_ context.Context, call tools.ToolCall) (tools.ToolResult, error) {
	return tools.ToolResult{ToolCallID: call.ID, ToolName: call.Name, Content: "ok"}, nil
}

func TestInnerCallsNameConsoleBrowserAndVisualise(t *testing.T) {
	rt, err := codemode.NewRuntime(stubCaller{}, codemode.Options{})
	if err != nil {
		t.Fatal(err)
	}
	res, err := rt.Eval(context.Background(), `
await console.sessions.list({cwd: "/tmp"});
await browser.open({url: "https://x.dev"});
await render({html: "<p>big</p>", title: "Chart"});
`, 10*time.Second)
	if err != nil {
		t.Fatal(err)
	}
	env := res.(tools.Envelope)
	want := []string{
		"console.sessions.list [cwd=/tmp]",
		"browser.open [url=https://x.dev]",
		"visualise [title=Chart]",
	}
	if len(env.Calls) != len(want) {
		t.Fatalf("calls = %#v", env.Calls)
	}
	for i, w := range want {
		if env.Calls[i].Summary != w {
			t.Errorf("call %d = %q, want %q", i, env.Calls[i].Summary, w)
		}
	}
}
