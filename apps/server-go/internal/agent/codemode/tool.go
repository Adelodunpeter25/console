package codemode

import (
	"context"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

type codeInput struct {
	Code      string `json:"code" jsonschema:"required,description=The JavaScript code to execute in the session REPL."`
	TimeoutMs int    `json:"timeout_ms,omitempty" jsonschema:"description=Evaluation timeout in milliseconds (default 600000, max 900000). Waiting for the user to answer does not count."`
}

type codeResetInput struct{}

// ChainingHint is the one setup line under evaluation in the bench A/B.
const ChainingHint = "Chain related steps in one call: read, decide, edit and verify together. Variables persist across calls; do not open a new code call for each step. Start independent reads, searches, fetches and commands together with Promise.all; they run in parallel."

func NewCodeTool(rt *Runtime) tools.Tool {
	description := "Execute JavaScript in the session REPL to orchestrate file operations, shell commands, searches, and tools. " + ChainingHint +
		" Built-in groups: " + builtinGroupLabels() + ". Call help({query}) for docs or describe({name}) for one."
	return tools.NewTool(
		"code",
		description,
		tools.TierRead,
		func(ctx context.Context, in codeInput) (any, error) {
			timeout := time.Duration(in.TimeoutMs) * time.Millisecond
			if timeout <= 0 {
				timeout = 10 * time.Minute
			} else if timeout > 15*time.Minute {
				timeout = 15 * time.Minute
			}
			return rt.Eval(ctx, in.Code, timeout)
		},
	)
}

// NewFailedCodeTool stands in for the code tool when its runtime did not start,
// so the model gets the reason and not silence.
func NewFailedCodeTool(cause error) tools.Tool {
	return tools.NewTool(
		"code",
		"Execute JavaScript in the session REPL. It failed to start in this turn; calling it returns the reason.",
		tools.TierRead,
		func(context.Context, codeInput) (any, error) {
			return nil, tools.NewToolError("Nothing ran: Console's script runtime failed to start (%v). Running the script again in this turn will not help. Tell the user.", cause)
		},
	)
}

// NewCodeResetTool returns the harness code_reset tool.
func NewCodeResetTool(rt *Runtime) tools.Tool {
	return tools.NewTool(
		"codeReset",
		"Reset the session JavaScript REPL state (clears all variables and in-memory session store).",
		tools.TierRead,
		func(ctx context.Context, in codeResetInput) (any, error) {
			if err := rt.Reset(); err != nil {
				return nil, tools.NewToolError("failed to reset codemode session: %v", err)
			}
			return "Code REPL session state reset." + rt.serverNote(), nil
		},
	)
}

// SetupHint is generated from builtinCatalog so its inventory cannot drift
// from help(), describe(), or the code tool description.
var SetupHint = buildSetupHint()

func buildSetupHint() string {
	return `# Code Mode Active
You interact with the workspace and tools through the ` + "`code`" + ` tool (JavaScript REPL).
Direct tools are replaced by asynchronous JavaScript functions inside the script.
` + ChainingHint + `
PLAN MODE: you are read-only until the user explicitly asks you to implement. Plan first; only then call await requestFullAccess("short reason") inside code and wait for approval.

- Reading: file(path) is formatted for display (header + line numbers); to modify a file use fileRaw(path) or edit(), never write(p, await file(p)).
- Editing files with template literals, dollar-brace interpolation, or regex literals: do not paste raw file text into a JS template literal — it will evaluate interpolations and cook backslash escapes (a regex backslash-s becomes a plain s, an invalid escape fails the whole call). Build old/new strings from single-quoted lines joined with newline, or escape every backtick and dollar-brace and double every backslash. Prefer small anchored edits. For read-modify-write use a function replacer (() => newText) so dollar patterns stay literal.
- Builtins by group:
` + builtinGroupLines() + `
- Discovery: help({query}) searches builtins, tools and their methods; describe(name) documents one.
- Subagents: spawnContext({prompt, name, role}) starts a background agent; you are notified with its summary when it finishes, so do not poll or wait.
- Harness tools that are not builtins are called as tools.<name>({...}); listTools() shows every one this run has.
- The user does NOT see images that tools return to you (MCP previews, screenshots, file(), viewMedia); they are model-only. Of images the script does not return, only the newest two are attached. When an image matters to your answer or is the deliverable, end the script with await showMedia(path) or await showImage(path), and never write as if the user already saw it. For an inline image with no file, pass it directly: showMedia({data, mimeType}) or showMedia(imagePart). Call showMedia once per finished file, at the end of the turn; earlier cards stay visible, so re-show only files that changed.
- MCP: use the mcp group above for configured services; do not use fetch/webSearch for them.

Pattern example:
` + "```js" + `
const status = (await $` + "`git status --porcelain`" + `).text();
if (status) log("Working tree dirty:", status);
await edit("config.json", '"debug": false', '"debug": true');
const test = await $({timeoutMs: 600000})` + "`npm test`" + `.nothrow();
if (!test.ok) throw new Error("Tests failed: " + test.stderr);
` + "```" + `
`
}
