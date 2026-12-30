// Tool executor: runs model-requested tool calls through the registry with
// permission resolution, emitting events.
package loop

import (
	"context"
	"log/slog"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/secrets"
)

type Executor struct {
	registry *tools.Registry
	modeMu   sync.RWMutex
	mode     permissions.Mode
	// OnBeforeExecute, when set, runs after permission is granted and
	// immediately before the tool executes — the last point where the
	// tool's input files are still untouched. Used by the run service to
	// capture pre-write content for the session file-change diff. Optional.
	OnBeforeExecute func(call tools.ToolCall, tool tools.Tool)
	// OnAfterExecute, when set, runs after every tool execution with its
	// result. Unlike provider events it also sees inner calls dispatched
	// from the codemode REPL (write/edit inside the code tool).
	OnAfterExecute func(call tools.ToolCall, result tools.ToolResult)
	// Guard, when set, confines write-capable tool calls to the session's
	// project root and fills in glob/grep roots that would otherwise resolve
	// against the server's launch directory. It rewrites the arguments it
	// approves, so the tool acts on the exact path that was checked. Optional.
	Guard *permissions.Guard
	// Remote runs calls on the account's other servers, which apply this
	// executor's mode themselves. Nil when there is none to use. Optional.
	Remote tools.ServerCalls
}

func NewExecutor(registry *tools.Registry, mode permissions.Mode) *Executor {
	return &Executor{registry: registry, mode: mode}
}

// Mode is the executor's current permission mode.
func (e *Executor) Mode() permissions.Mode {
	e.modeMu.RLock()
	defer e.modeMu.RUnlock()
	return e.mode
}

// SetMode changes the mode mid-run; calls resolved afterwards use it.
func (e *Executor) SetMode(mode permissions.Mode) {
	e.modeMu.Lock()
	defer e.modeMu.Unlock()
	e.mode = mode
}

// IsPlanMode reports whether the executor is currently in plan mode; tools
// that are only meaningful there (requestFullAccess) use it to answer
// sensibly when called in another mode.
func (e *Executor) IsPlanMode() bool {
	return e.Mode() == permissions.PlanMode
}

// Registry exposes the executor's tool registry.
func (e *Executor) Registry() *tools.Registry {
	return e.registry
}

// Execute resolves permissions, runs the tool, and always returns a
// ToolResult (tool failures become isError results; only abort failures
// surface as errors). Stored secrets are hidden in the result.
func (e *Executor) Execute(ctx context.Context, call tools.ToolCall) (tools.ToolResult, error) {
	result, err := e.execute(ctx, call)
	return RedactResult(result), err
}

// RedactResult hides stored secrets in what a tool returned.
func RedactResult(result tools.ToolResult) tools.ToolResult {
	result.Content = secrets.RedactValue(result.Content)
	result.Data = secrets.RedactValue(result.Data)
	if result.McpApp != nil {
		app := *result.McpApp
		app.Result = []byte(secrets.Redact(string(app.Result)))
		result.McpApp = &app
	}
	return result
}

func (e *Executor) execute(ctx context.Context, call tools.ToolCall) (tools.ToolResult, error) {
	tool, err := e.registry.Get(call.Name)
	if err != nil {
		return e.errResult(call, err.Error()), nil
	}

	mode := e.Mode()
	decision := permissions.Resolve(mode, tool.Tier())
	// A plan-safe tool (writePlan, createArtifact, updateArtifact) is the kind
	// of write plan mode permits: each is confined to its own store and needs
	// no approval, so it is not denied.
	if mode == permissions.PlanMode {
		if safe, ok := tool.(tools.PlanSafe); ok && safe.PlanSafe() {
			decision = permissions.Allow
		}
	}
	if decision == permissions.Deny {
		return tools.ToolResult{
			ToolCallID: call.ID,
			ToolName:   call.Name,
			Content:    deniedMessage(call.Name, mode),
			IsError:    true,
			Args:       call.Arguments,
		}, nil
	}

	if ctx.Err() != nil {
		return e.errResult(call, abortedMessage), nil
	}
	// The guard runs before OnBeforeExecute so a rejected call never triggers
	// a snapshot of files it was not going to touch.
	if e.Guard != nil {
		args, err := e.Guard.Check(call)
		if err != nil {
			return e.errResult(call, err.Error()), nil
		}
		call.Arguments = args
	}
	if e.OnBeforeExecute != nil {
		e.OnBeforeExecute(call, tool)
	}
	out, err := executeToolCall(ctx, tool, call)
	if err != nil {
		// Every tool failure (including ask timeouts and "Run ended"
		// rejections) becomes an isError result the model can react to,
		// it never tears down the whole run.
		return e.errResult(call, e.failureMessage(ctx, err)), nil
	}
	slog.Debug("tool executed", "tool", call.Name, "call", call.ID)
	content, isError := any(out), false
	var visual *tools.VisualArtifact
	var html *tools.HtmlArtifact
	var mcpApp *tools.McpAppArtifact
	var calls []tools.InnerCall
	var data any
	if envelope, ok := out.(tools.Envelope); ok {
		content, isError, visual, html, mcpApp, calls, data = envelope.Content, envelope.IsError, envelope.Visual, envelope.Html, envelope.McpApp, envelope.Calls, envelope.Data
	}
	result := tools.ToolResult{
		ToolCallID: call.ID,
		ToolName:   call.Name,
		Content:    content,
		IsError:    isError,
		Args:       call.Arguments,
		Visual:     visual,
		Html:       html,
		McpApp:     mcpApp,
		Calls:      calls,
		Data:       data,
	}
	if e.OnAfterExecute != nil {
		e.OnAfterExecute(call, result)
	}
	return result, nil
}

// Servers is how this executor's calls reach the account's other servers, or
// nil.
func (e *Executor) Servers() tools.ServerCalls { return e.Remote }

// executeToolCall prefers CallAwareTool.ExecuteCall (full call incl. id)
// over plain argument execution.
func executeToolCall(ctx context.Context, tool tools.Tool, call tools.ToolCall) (any, error) {
	if aware, ok := tool.(tools.CallAwareTool); ok {
		return aware.ExecuteCall(ctx, call)
	}
	return tool.Execute(ctx, call.Arguments)
}

const abortedMessage = "Tool execution cancelled by user abort."

// failureMessage prefers the abort message when the run was cancelled so
// the model (and transcript) sees why, not a raw "context canceled".
func (e *Executor) failureMessage(ctx context.Context, err error) string {
	if ctx.Err() != nil {
		return abortedMessage
	}
	return err.Error()
}

func (e *Executor) errResult(call tools.ToolCall, errMsg string) tools.ToolResult {
	return tools.ToolResult{
		ToolCallID: call.ID,
		ToolName:   call.Name,
		Content:    errMsg,
		IsError:    true,
		Args:       call.Arguments,
	}
}

// deniedMessage explains a deny so the model does not retry. In plan mode it
// says what to do instead: the model is otherwise left guessing why a write
// that worked a turn ago now fails.
func deniedMessage(tool string, mode permissions.Mode) string {
	if mode == permissions.PlanMode {
		return tools.NewToolError("Tool '%s' is denied: plan mode is read-only. Call await requestFullAccess('short reason') in code to request write access; plan with writePlan meanwhile.", tool).Error()
	}
	return tools.NewToolError("Tool '%s' is denied in %s mode.", tool, mode).Error()
}
