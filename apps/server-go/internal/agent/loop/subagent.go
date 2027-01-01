// Subagent tool: delegate a focused sub-task to an isolated nested agent
// run: no-subagent recursion, start/activity/end lifecycle events, text
// summary result. The nested run persists nothing (in-memory agent);
// lifecycle is reported through OnEvent for the parent to broadcast/persist.
package loop

import (
	"context"
	"errors"
	"fmt"
	"github.com/MoeForge/moego/json"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
)

// SubagentContext wires a subagent tool run. A nil context yields the
// simulated no-model response (used for static registration).
type SubagentContext struct {
	Provider Provider
	// Model is the parent's model ID; the nested run reuses it (providers
	// such as Claude reject requests with an empty model).
	Model string
	Tools []tools.Tool
	// ToolSource, when set, overrides Tools with the parent's tools as they
	// are when the subagent starts, so groups the parent loaded mid-run
	// (e.g. MCP servers) carry over.
	ToolSource func() []tools.Tool
	// NestedTools, when set, receives the subagent's own registry and executor
	// and adds the tools that must be bound to them: loadTools, and the code
	// REPL, whose calls run on the executor it was built with. server is where
	// the subagent starts working, "" for this server.
	NestedTools func(registry *tools.Registry, executor *Executor, server string) error
	// ToolDefs, when set, overrides the provider tool list exposed to the
	// subagent (used by codemode to expose only the REPL tools).
	ToolDefs     func() []tools.Definition
	SystemPrompt string
	// Setup is the parent's per-session setup, sent as a leading message.
	Setup string
	// ApprovalMode is the parent run's permission mode. A subagent inherits its
	// parent's tools, so it must inherit the parent's authority too: it may not
	// act with more permission than the run that spawned it. Zero value means
	// plan mode, which is the safe default for a run that did not say.
	ApprovalMode permissions.Mode
	// CurrentMode, when set, supplies the parent's mode at spawn time, so a
	// mid-run upgrade reaches subagents started afterwards.
	CurrentMode func() permissions.Mode
	// Guard is the parent run's path guard. A subagent holds the same tools,
	// so it must be confined to the same project root; nil means unguarded.
	Guard *permissions.Guard
	// OnEvent receives subagent lifecycle events (start/activity/end).
	OnEvent func(Event)
	// Usage, when set, receives each finished subagent run's token usage.
	Usage *UsageTracker
	// BackgroundWork, when set, registers detached subagent runs and queues
	// their terminal summaries without blocking the parent tool call.
	BackgroundWork *background.Manager
	SessionID      string
	ParentRunID    string
	// AccountID pins the subagent to the parent run's account credential
	// (decision 7): the nested agent's turns load that account's file
	// directly instead of re-resolving the provider's active account.
	AccountID string
	// Lookup resolves a provider id so a model given as "provider/model" can
	// run on another provider. Nil keeps every subagent on the parent's.
	Lookup func(id string) (Provider, error)
	// ProviderID is the parent's provider id; the parent's account applies
	// only while the subagent stays on it.
	ProviderID string
}

// SubagentStartInfo opens a subagent run.
type SubagentStartInfo struct {
	SubagentID     string `json:"subagentId"`
	ParentToolCall string `json:"parentToolCallId,omitempty"`
	Name           string `json:"name"`
	Role           string `json:"role"`
	Prompt         string `json:"prompt"`
	// Model the subagent runs on when the caller overrode the parent's;
	// empty means the parent run's model.
	Model string `json:"model,omitempty"`
}

// SubagentActivityInfo tracks one nested tool call.
type SubagentActivityInfo struct {
	SubagentID string `json:"subagentId"`
	TurnIndex  int    `json:"turnIndex"`
	ToolCallID string `json:"toolCallId,omitempty"`
	ToolName   string `json:"toolName,omitempty"`
	Args       any    `json:"args,omitempty"`
	Status     string `json:"status"`
	Error      string `json:"error,omitempty"`
}

// SubagentEndInfo closes a subagent run.
type SubagentEndInfo struct {
	SubagentID string `json:"subagentId"`
	Status     string `json:"status"` // completed | aborted | error
	Summary    string `json:"summary,omitempty"`
	Error      string `json:"error,omitempty"`
	TotalTurns int    `json:"totalTurns"`
}

type subagentInput struct {
	Prompt     string `json:"prompt" jsonschema:"required,description=Clear, actionable task description for the subagent"`
	Name       string `json:"name" jsonschema:"required,description=Name or identifier for the subagent to help differentiate it from other instances"`
	Role       string `json:"role,omitempty" jsonschema:"description=Role or job title for the subagent (e.g. 'Codebase Inspector', 'Test Runner')"`
	Background *bool  `json:"background,omitempty" jsonschema:"description=Run in the background and return immediately (default). You are notified automatically when it finishes with its summary, so do not poll or wait. Set false only when you need the result inline before continuing."`
	Model      string `json:"model,omitempty" jsonschema:"description=Model ID the subagent runs on. Use provider/model (e.g. opencode/muse-ember-1.1) to run on another provider; a bare ID uses the parent run's provider. Omit to use the parent run's model."`
}

// subagentJob is the identity shared by a subagent's lifecycle events and its
// detached background-work record. Both must use the same id so a completion
// can be matched to the row the parent saw when the run started.
type subagentJob struct {
	ID      string
	CallID  string
	Prompt  string
	Name    string
	Role    string
	Model   string
	Partial bool
	start   StartServer
}

// StartServer is the server a subagent works on from its first call.
type StartServer struct {
	Server string
	// Note tells the subagent so.
	Note string
}

type startServerKey struct{}

// WithStartServer makes a subagent started under ctx begin on another server.
func WithStartServer(ctx context.Context, start StartServer) context.Context {
	return context.WithValue(ctx, startServerKey{}, start)
}

func newSubagentJob(callID, prompt, name, role, model string) subagentJob {
	return subagentJob{
		ID:     "subagent-" + newMessageID()[4:],
		CallID: callID,
		Prompt: prompt,
		Name:   name,
		Role:   role,
		Model:  model,
	}
}

func (j subagentJob) metadata() map[string]string {
	meta := map[string]string{
		"subagent_id":    j.ID,
		"parent_call_id": j.CallID,
		"name":           j.Name,
		"role":           j.Role,
		"prompt":         shortText(j.Prompt, 120),
	}
	if j.Model != "" {
		meta["model"] = j.Model
	}
	if j.Partial {
		meta["partial"] = "true"
	}
	return meta
}

func shortText(text string, max int) string {
	runes := []rune(text)
	if len(runes) <= max {
		return text
	}
	return string(runes[:max]) + "…"
}

// NewSubagentTool builds the "subagent" tool. With a nil context it
// returns the simulated response (no nested run).
func NewSubagentTool(ctx *SubagentContext) tools.Tool {
	inner := tools.NewTool("subagent", "Delegate a focused sub-task to an isolated subagent. It runs in the background by default; you are notified when it finishes, so do not poll or wait.", tools.TierRead,
		func(ctx context.Context, in subagentInput) (any, error) {
			return nil, tools.NewToolError("subagent requires call context")
		})
	return &subagentTool{Tool: inner, context: ctx}
}

type subagentTool struct {
	tools.Tool
	context *SubagentContext
}

func (t *subagentTool) Execute(ctx context.Context, arguments json.RawMessage) (any, error) {
	return t.ExecuteCall(ctx, tools.ToolCall{Arguments: arguments})
}

func (t *subagentTool) ExecuteCall(ctx context.Context, call tools.ToolCall) (any, error) {
	var in subagentInput
	if len(call.Arguments) > 0 {
		if err := json.Unmarshal(call.Arguments, &in); err != nil {
			return nil, tools.NewToolError("Invalid arguments for subagent: %v", err)
		}
	}
	role := in.Role
	if role == "" {
		role = "Subagent Researcher"
	}
	displayName := in.Name
	if displayName == "" {
		displayName = "Subagent"
	}
	if t.context == nil {
		return textResult(fmt.Sprintf("Subagent [%s] simulated run for: %q\n(No active provider attached to task tool context)", displayName, in.Prompt)), nil
	}
	job := newSubagentJob(call.ID, in.Prompt, displayName, role, strings.TrimSpace(in.Model))
	job.start, _ = ctx.Value(startServerKey{}).(StartServer)
	if in.Background == nil || *in.Background {
		return t.context.startBackground(ctx, &job)
	}
	return t.context.runForeground(ctx, &job)
}

// subagentForegroundTimeout is how long a foreground subagent may hold the
// parent tool call open. Past it the run is promoted to background work
// instead of blocking the parent turn, mirroring the bash tool's
// foreground-to-background promotion.
const subagentForegroundTimeout = 2 * time.Minute

// subagentMaxTurns bounds a nested run's tool turns. A hit returns the findings
// so far instead of an error or an unbounded run.
const subagentMaxTurns = 150

const subagentReportFormat = `When the task is done, report compactly in these lines:
Answer: <direct answer>
Evidence: <file:line or URL for each key claim>
Changes: <files changed, or none>
Risks: <remaining risk or follow-up, or none>
Keep the whole report under 2000 words and do not paste tool transcripts.`

// runForeground runs a subagent while the parent waits, then promotes it to
// background work once subagentForegroundTimeout elapses. The run is detached
// from the parent's cancellation only after promotion; while waiting, the
// parent's ctx is watched so aborting the run still stops the subagent.
func (c *SubagentContext) runForeground(ctx context.Context, job *subagentJob) (any, error) {
	// Without background-work wiring there is nothing to promote to; run inline.
	if c.BackgroundWork == nil || c.SessionID == "" {
		return c.run(ctx, job)
	}

	runCtx, cancel := context.WithCancel(context.WithoutCancel(ctx))
	type outcome struct {
		result any
		err    error
	}
	done := make(chan outcome, 1)
	go func() {
		defer crashreport.Recover()
		result, err := c.run(runCtx, job)
		done <- outcome{result: result, err: err}
	}()

	timer := time.NewTimer(subagentForegroundTimeout)
	defer timer.Stop()
	select {
	case <-ctx.Done():
		cancel()
		return nil, tools.NewToolError("Subagent [%s] cancelled by user abort.", job.Name)
	case out := <-done:
		cancel()
		return out.result, out.err
	case <-timer.C:
		work, err := c.BackgroundWork.Register(background.Options{
			SessionID: c.SessionID, ParentRunID: c.ParentRunID, ParentCallID: job.CallID,
			Kind:     background.KindSubagent,
			Metadata: job.metadata(),
		})
		if err != nil {
			cancel()
			return nil, tools.NewToolError("Subagent [%s] could not be moved to the background: %v", job.Name, err)
		}
		if err := c.BackgroundWork.SetCancel(work.ID, cancel); err != nil {
			cancel()
			return nil, tools.NewToolError("Subagent [%s] could not be moved to the background: %v", job.Name, err)
		}
		go func() {
			defer crashreport.Recover()
			out := <-done
			c.completeBackground(work.ID, job, runCtx, out.result, out.err)
		}()
		return textResult(fmt.Sprintf(
			"Subagent [%s] was still running after %s, so it was moved to the background.\nBackground work: %s\nYou are notified automatically when it finishes; do not poll or wait.",
			job.Name, subagentForegroundTimeout, work.ID)), nil
	}
}

func (c *SubagentContext) startBackground(ctx context.Context, job *subagentJob) (any, error) {
	if c.BackgroundWork == nil || c.SessionID == "" {
		// No manager to deliver a later notice through: wait inline instead of
		// starting work whose result would never reach the parent.
		return c.run(ctx, job)
	}
	work, err := c.BackgroundWork.Register(background.Options{
		SessionID: c.SessionID, ParentRunID: c.ParentRunID, ParentCallID: job.CallID,
		Kind:     background.KindSubagent,
		Metadata: job.metadata(),
	})
	if err != nil {
		return nil, tools.NewToolError("Could not start background subagent: %v", err)
	}
	childCtx, cancel := context.WithCancel(context.Background())
	if err := c.BackgroundWork.SetCancel(work.ID, cancel); err != nil {
		cancel()
		return nil, tools.NewToolError("Could not start background subagent: %v", err)
	}
	go func() {
		defer crashreport.Recover()
		result, runErr := c.run(childCtx, job)
		c.completeBackground(work.ID, job, childCtx, result, runErr)
	}()
	return textResult(fmt.Sprintf(
		"Started background subagent [%s] (%s).\nBackground work: %s\nYou are notified automatically when it finishes with its summary; do not poll or wait. Keep working or end your turn.",
		job.Name, job.ID, work.ID)), nil
}

// completeBackground records a detached subagent run's terminal state. The
// nested runner already emitted the detailed lifecycle events; the manager
// owns the compact completion callback delivered to the parent.
func (c *SubagentContext) completeBackground(workID string, job *subagentJob, ctx context.Context, result any, runErr error) {
	status := background.StatusCompleted
	summary := subagentSummary(result)
	failure := ""
	if runErr != nil {
		if errors.Is(ctx.Err(), context.Canceled) {
			status = background.StatusCancelled
			failure = "Subagent was cancelled"
		} else {
			status = background.StatusFailed
			failure = runErr.Error()
		}
		summary = ""
	}
	_, _ = c.BackgroundWork.Complete(workID, c.SessionID, status, summary, failure, job.metadata())
}

func (c *SubagentContext) run(ctx context.Context, job *subagentJob) (any, error) {
	runCtx, stop := context.WithCancel(ctx)
	defer stop()
	emit := func(kind EventKind, subagent any) {
		if c.OnEvent != nil {
			c.OnEvent(Event{Kind: kind, Subagent: subagent})
		}
	}
	emit(EventSubagentStart, SubagentStartInfo{
		SubagentID: job.ID, ParentToolCall: job.CallID,
		Name: job.Name, Role: job.Role, Prompt: job.Prompt, Model: job.Model,
	})

	source := c.Tools
	if c.ToolSource != nil {
		source = c.ToolSource()
	}
	nested := make([]tools.Tool, 0, len(source))
	for _, t := range source {
		// No recursion, and never the parent's REPL or loadTools: NestedTools
		// adds ones bound to this run.
		switch t.Name() {
		case "subagent":
			continue
		case "loadTools", "code", "codeReset":
			if c.NestedTools != nil {
				continue
			}
		}
		nested = append(nested, t)
	}
	registry := tools.NewRegistry(nested...)
	mode := c.ApprovalMode
	if c.CurrentMode != nil {
		mode = c.CurrentMode()
	}
	if mode == "" {
		mode = permissions.PlanMode
	}
	executor := NewExecutor(registry, mode)
	executor.Guard = c.Guard
	if c.NestedTools != nil {
		if err := c.NestedTools(registry, executor, job.start.Server); err != nil {
			emit(EventSubagentEnd, SubagentEndInfo{SubagentID: job.ID, Status: "error", Error: err.Error()})
			return nil, tools.NewToolError("Subagent [%s] could not start: %v", job.Name, err)
		}
	}
	provider, accountID, model := c.Provider, c.AccountID, c.Model
	if job.Model != "" {
		model = job.Model
		// Only a known provider id counts as a prefix: model ids such as
		// "anthropic/claude-x" contain a slash of their own.
		if id, rest, ok := strings.Cut(job.Model, "/"); ok && c.Lookup != nil {
			if p, err := c.Lookup(id); err == nil {
				if strings.TrimSpace(rest) == "" {
					emit(EventSubagentEnd, SubagentEndInfo{SubagentID: job.ID, Status: "error", Error: "missing model after provider"})
					return nil, tools.NewToolError("Subagent [%s] could not start: model %q has no model after the provider", job.Name, job.Model)
				}
				provider, model = p, rest
				if id != c.ProviderID {
					accountID = ""
				}
			}
		}
	}
	agent := New(provider, executor, nil)
	agent.SystemPrompt = fmt.Sprintf("You are a specialized subagent (%s).\n%s\n%s", job.Role, c.SystemPrompt, subagentReportFormat)
	agent.Setup = c.Setup
	agent.Model = model
	agent.AccountID = accountID

	if c.Usage != nil {
		defer func() { c.Usage.AddSubagent(agent.Usage.Snapshot()) }()
	}
	agent.ToolDefs = registry.Definitions
	if c.ToolDefs != nil {
		agent.ToolDefs = c.ToolDefs
	}
	prompt := job.Prompt
	if job.start.Note != "" {
		prompt += "\n\n" + job.start.Note
	}
	events, err := agent.Run(runCtx, randomSubSession(), prompt, agent.ToolDefs())
	if err != nil {
		emit(EventSubagentEnd, SubagentEndInfo{SubagentID: job.ID, Status: "error", Error: err.Error()})
		return nil, err
	}
	var summary strings.Builder
	turnIndex, totalTurns := 0, 0
	callArgs := map[string]any{}
	for {
		event, err, ok := events.Next()
		if !ok {
			if err != nil {
				if job.Partial {
					break
				}
				if ctx.Err() != nil {
					emit(EventSubagentEnd, SubagentEndInfo{SubagentID: job.ID, Status: "aborted", Summary: fmt.Sprintf("Subagent [%s] cancelled by user abort.", job.Name), TotalTurns: totalTurns})
					return fmt.Sprintf("Subagent [%s] cancelled by user abort.", job.Name), tools.NewToolError("Subagent [%s] cancelled by user abort.", job.Name)
				}
				emit(EventSubagentEnd, SubagentEndInfo{SubagentID: job.ID, Status: "error", Error: err.Error(), TotalTurns: totalTurns})
				return nil, err
			}
			break
		}
		if job.Partial {
			continue
		}
		switch event.Kind {
		case EventText:
			summary.WriteString(event.Text)
		case EventToolCall:
			if event.Call != nil {
				totalTurns = turnIndex + 1
				callArgs[event.Call.ID] = jsonAny(event.Call.Arguments)
				emit(EventSubagentActivity, SubagentActivityInfo{
					SubagentID: job.ID, TurnIndex: turnIndex,
					ToolCallID: event.Call.ID, ToolName: event.Call.Name,
					Args: callArgs[event.Call.ID], Status: "running",
				})
			}
		case EventToolResult:
			if event.Result != nil {
				status := "completed"
				errText := ""
				if event.Result.IsError {
					status = "error"
					errText = fmt.Sprint(event.Result.Content)
				}
				emit(EventSubagentActivity, SubagentActivityInfo{
					SubagentID: job.ID, TurnIndex: turnIndex,
					ToolCallID: event.Result.ToolCallID, ToolName: event.Result.ToolName,
					Args: callArgs[event.Result.ToolCallID], Status: status, Error: errText,
				})
				turnIndex++
				if turnIndex >= subagentMaxTurns {
					job.Partial = true
					stop()
				}
			}
		}
	}
	final := strings.TrimSpace(summary.String())
	if final == "" {
		final = "Subagent finished with no text output."
	}
	if job.Partial {
		final = fmt.Sprintf("PARTIAL (turn cap %d reached):\n%s", subagentMaxTurns, final)
	}
	emit(EventSubagentEnd, SubagentEndInfo{SubagentID: job.ID, Status: "completed", Summary: final, TotalTurns: totalTurns})
	return textResult(fmt.Sprintf("Subagent [%s] Completed Task:\n%s", job.Name, final)), nil
}

// textResult wraps a formatted string as the MCP-style content array that is
// always sent over the wire (mirrors tools.textResult; duplicated here since
// it is unexported across the package boundary).
func textResult(text string) []map[string]any {
	return []map[string]any{{"type": "text", "text": text}}
}

func subagentSummary(result any) string {
	parts, ok := result.([]map[string]any)
	if !ok {
		return "Subagent completed."
	}
	for _, part := range parts {
		if text, ok := part["text"].(string); ok {
			return strings.TrimSpace(text)
		}
	}
	return "Subagent completed."
}

func randomSubSession() string {
	return "subagent-session-" + newMessageID()[4:]
}
