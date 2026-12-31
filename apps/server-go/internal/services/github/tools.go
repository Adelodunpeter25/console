package github

import (
	"context"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

type githubInput struct {
	Code      string `json:"code" jsonschema:"description=JavaScript to run with the preinstalled github object, e.g. github.pr.list(). Variables persist between calls; use print() for narration."`
	TimeoutMs int    `json:"timeout_ms,omitempty" jsonschema:"description=Execution budget in milliseconds. Defaults to 300000 (5 minutes); a runaway script is stopped and reported as unknown completion."`
}

type githubTool struct {
	tools.Tool
	manager   *Manager
	sessionID string
	projectID string
	mode      func() string
	// guest and repo are set for a chat that lives on another server.
	guest bool
	repo  string
}

// NewGuestGitHubTool is the github tool for a chat that lives on another
// server and works on repo (owner/name). It uses this server's sign-in.
func NewGuestGitHubTool(manager *Manager, chat, repo string, mode func() string) tools.Tool {
	t := NewGitHubTool(manager, "", "", mode).(*githubTool)
	t.sessionID, t.guest, t.repo = chat, true, repo
	return t
}

// NewGitHubTool builds the `github` tool. mode reports the run's approval mode
// at the time of a call.
func NewGitHubTool(manager *Manager, sessionID, projectID string, mode func() string) tools.Tool {
	inner := tools.NewTool("github",
		"Run JavaScript against the github API (github.pr.list(), github.ci.runs(), github.issues.list(), ...). One call can inspect pull requests, CI runs, issues, branches and diffs, or open and update them, and attach this session to pull requests you work on. Methods return their data directly. Use github.help() and github.describe({name}) to discover methods and arguments. Variables persist until githubReset.",
		tools.TierRead,
		func(ctx context.Context, in githubInput) (any, error) {
			return nil, tools.NewToolError("github requires call context")
		})
	return &githubTool{Tool: inner, manager: manager, sessionID: sessionID, projectID: projectID, mode: mode}
}

func (t *githubTool) Methods() []string { return MethodSignatures() }

func (t *githubTool) PlanSafe() bool { return true }

func (t *githubTool) Execute(ctx context.Context, arguments json.RawMessage) (any, error) {
	var in githubInput
	if err := json.Unmarshal(arguments, &in); err != nil {
		return nil, tools.NewToolError("Invalid arguments for github: %v", err)
	}
	timeout := time.Duration(in.TimeoutMs) * time.Millisecond
	runtime, err := t.manager.sessionRuntime(t.sessionID, t.projectID)
	if err == nil {
		// The mode can change within a turn, when the user approves Full
		// Access, so it is read on every call.
		runtime.SetCeiling(t.mode())
		if t.guest {
			runtime.sessionID, runtime.guest, runtime.guestRepo = "", true, t.repo
		}
	}
	if err != nil {
		return nil, tools.NewToolError("github kernel unavailable: %v", err)
	}
	return runtime.Eval(ctx, in.Code, timeout)
}

type githubResetTool struct {
	tools.Tool
	manager   *Manager
	sessionID string
}

func NewGitHubResetTool(manager *Manager, sessionID string) tools.Tool {
	inner := tools.NewTool("githubReset",
		"Forget the github session: clear every variable and binding created by prior github calls. The github object itself is reinstalled fresh.",
		tools.TierRead,
		func(ctx context.Context, in struct{}) (any, error) {
			return nil, tools.NewToolError("githubReset requires call context")
		})
	return &githubResetTool{Tool: inner, manager: manager, sessionID: sessionID}
}

func (t *githubResetTool) Execute(ctx context.Context, arguments json.RawMessage) (any, error) {
	t.manager.Drop(t.sessionID)
	return textResult("GitHub session cleared. Variables are gone; call github to start fresh."), nil
}

func textResult(text string) []map[string]any {
	return []map[string]any{{"type": "text", "text": text}}
}
