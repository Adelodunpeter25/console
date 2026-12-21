package codemode

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"fmt"
	"github.com/MoeForge/moego/json"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/mcp"
)

// Caller executes tool calls and exposes the tool registry.
type Caller interface {
	Execute(ctx context.Context, call tools.ToolCall) (tools.ToolResult, error)
	Registry() *tools.Registry
}

// CallTrace records one tool execution inside a script.
type CallTrace struct {
	Tool     string
	Summary  string
	Duration time.Duration
	IsError  bool
	ErrMsg   string
}

// Runtime is one persistent JavaScript REPL session for codemode.
type Runtime struct {
	mu     sync.Mutex
	kernel *jskernel.Runtime
	caller Caller
	opts   Options
	store  map[string]any
	traces []CallTrace
	visual *tools.VisualArtifact
	html   *tools.HtmlArtifact
	mcpApp *tools.McpAppArtifact
}

// Options configures optional capabilities installed in the REPL.
type Options struct {
	// MCP supplies the manager backing the mcp.* namespace, resolved on
	// every call so runtimes cached before the manager was attached
	// still reach it.
	MCP func() *mcp.Manager
	// Mode supplies the run's current approval mode for MCP tier checks.
	Mode func() permissions.Mode
}

// NewRuntime builds and initializes a persistent codemode interpreter.
func NewRuntime(caller Caller, opts Options) (*Runtime, error) {
	r := &Runtime{
		caller: caller,
		opts:   opts,
		store:  make(map[string]any),
	}
	kernel, err := r.newKernel()
	if err != nil {
		return nil, err
	}
	r.kernel = kernel
	return r, nil
}

// newKernel builds an interpreter whose methods are bound to r. Reset must go
// through it too: a kernel bound to any other Runtime would never see r's
// later SetCaller calls and would keep running with a past turn's permissions.
func (r *Runtime) newKernel() (*jskernel.Runtime, error) {
	methods := (&mcpBridge{manager: r.opts.MCP, mode: r.mcpMode, onApp: r.setMcpApp}).methods()
	methods = append(methods, []jskernel.Method{
		{Name: "call",
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				return r.dispatchCall(ctx, args)
			},
		},
		{
			Name: "searchTools",
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				return r.searchTools(ctx, args)
			},
		},
		{
			Name: "describeTool",
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				return r.describeTool(ctx, args)
			},
		},
		{
			Name: "help",
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				return helpHandler(args, r.registeredTools())
			},
		},
		{
			Name: "describe",
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				return describeHandler(args, r.registeredTools())
			},
		},
		{
			Name: "store",
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				return r.setStore(ctx, args)
			},
		},
		{
			Name: "load",
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				return r.getStore(ctx, args)
			},
		},
	}...)

	kernelOpts := jskernel.Options{
		Root:         "__harness",
		PlainResults: true,
		Timeout:      15 * time.Minute,
	}

	kernel, err := jskernel.New(kernelOpts, methods)
	if err != nil {
		return nil, err
	}
	if err := kernel.RunInitScript(bootstrapScript); err != nil {
		return nil, fmt.Errorf("codemode bootstrap failed: %w", err)
	}
	return kernel, nil
}

// setMcpApp keeps the latest MCP App marker of this eval, the same way a
// registry tool's marker is kept in dispatchCall.
func (r *Runtime) setMcpApp(app *tools.McpAppArtifact) {
	r.mu.Lock()
	r.mcpApp = app
	r.mu.Unlock()
}

// mcpMode is the bridge's approval-mode supplier. It follows the current
// caller (swapped per run by SetCaller), so a cached REPL runtime applies
// the running turn's mode; opts.Mode is only a fallback for callers that
// carry no mode of their own.
func (r *Runtime) mcpMode() permissions.Mode {
	r.mu.Lock()
	caller, fallback := r.caller, r.opts.Mode
	r.mu.Unlock()
	if mc, ok := caller.(interface{ Mode() permissions.Mode }); ok && mc != nil {
		return mc.Mode()
	}
	if fallback != nil {
		return fallback()
	}
	return permissions.PlanMode
}

// SetCaller updates the caller used for tool execution.
func (r *Runtime) SetCaller(caller Caller) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.caller = caller
}

// Reset clears session-scoped store variables and rebuilds the kernel.
func (r *Runtime) Reset() error {
	kernel, err := r.newKernel()
	if err != nil {
		return err
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	r.store = make(map[string]any)
	r.traces = nil
	r.kernel = kernel
	return nil
}

// Eval executes JavaScript code against the persistent session kernel.
func (r *Runtime) Eval(ctx context.Context, code string, timeout time.Duration) (any, error) {
	r.mu.Lock()
	r.traces = nil
	r.visual = nil
	r.html = nil
	r.mcpApp = nil
	kernel := r.kernel
	r.mu.Unlock()

	res, evalErr := kernel.Eval(ctx, code, timeout)

	r.mu.Lock()
	traces := make([]CallTrace, len(r.traces))
	copy(traces, r.traces)
	capturedVisual := r.visual
	capturedHtml := r.html
	capturedMcpApp := r.mcpApp
	r.mu.Unlock()

	traceText := formatTraces(traces)

	if evalErr != nil {
		msg := evalErr.Error()
		var kernelErr *jskernel.Error
		if errors.As(evalErr, &kernelErr) {
			msg = kernelErr.Report()
		}
		if traceText != "" {
			msg += "\n\n" + traceText
		}
		return tools.Envelope{Content: msg, IsError: true, Calls: innerCalls(traces)}, nil
	}

	content := contentParts(res)
	if traceText != "" {
		content = append(content, map[string]any{"type": "text", "text": traceText})
	}
	if len(content) == 0 {
		content = append(content, map[string]any{"type": "text", "text": "Done (no output)"})
	}

	return tools.Envelope{Content: content, IsError: false, Visual: capturedVisual, Html: capturedHtml, McpApp: capturedMcpApp, Calls: innerCalls(traces)}, nil
}

func mergeVisualArtifacts(existing, next *tools.VisualArtifact) *tools.VisualArtifact {
	if existing == nil || existing.Version != 1 || next.Version != 1 {
		return next
	}
	var a, b struct {
		Version  uint32            `json:"version"`
		Title    string            `json:"title,omitempty"`
		Subtitle string            `json:"subtitle,omitempty"`
		Blocks   []json.RawMessage `json:"blocks"`
	}
	if json.Unmarshal(existing.Spec, &a) != nil || json.Unmarshal(next.Spec, &b) != nil {
		return next
	}
	a.Blocks = append(a.Blocks, b.Blocks...)
	if b.Title != "" {
		a.Title = b.Title
	}
	if b.Subtitle != "" {
		a.Subtitle = b.Subtitle
	}
	merged, err := json.Marshal(a)
	if err != nil {
		return next
	}
	return &tools.VisualArtifact{Version: 1, Spec: merged}
}

func (r *Runtime) recordTrace(trace CallTrace) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.traces = append(r.traces, trace)
}

func (r *Runtime) dispatchCall(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	toolName, _ := args["tool"].(string)
	if toolName == "" {
		return nil, errors.New("tool name is required")
	}

	switch toolName {
	case "fetch":
		toolName = "webFetch"
	case "file":
		toolName = "readFile"
	case "write":
		toolName = "writeFile"
	case "edit":
		toolName = "editFile"
	case "list":
		toolName = "listDir"
	default:
		toolName = tools.CanonicalName(toolName)
	}

	input, _ := args["input"].(map[string]any)
	if input == nil {
		input = map[string]any{}
	}

	summary := tools.InnerCallSummary(toolName, input)
	if method, _ := args["method"].(string); method != "" {
		shown, _ := args["args"].(map[string]any)
		summary = tools.InnerCallSummary(toolName+"."+method, shown)
	}

	r.mu.Lock()
	caller := r.caller
	r.mu.Unlock()

	if caller == nil {
		return nil, errors.New("tool caller not available")
	}

	rawArgs, err := json.Marshal(input)
	if err != nil {
		return nil, fmt.Errorf("marshal tool input: %w", err)
	}

	id := generateCallID()
	start := time.Now()
	res, execErr := caller.Execute(ctx, tools.ToolCall{
		ID:        id,
		Name:      toolName,
		Arguments: rawArgs,
	})
	dur := time.Since(start)

	// A tool that is not in this run's registry cannot be reached by any name,
	// so answer with the call that can work instead of the executor's bare
	// rejection. Capability tools are the common case: the model tries
	// computer(...) because the /computer-use skill talks about "the computer
	// tool", and the only valid spelling is tools.computer(...).
	if execErr != nil {
		if _, getErr := caller.Registry().Get(toolName); getErr != nil {
			execErr = toolNameError(toolName, caller.Registry().Names())
		}
	}

	if execErr != nil {
		r.recordTrace(CallTrace{
			Tool:     toolName,
			Summary:  summary,
			Duration: dur,
			IsError:  true,
			ErrMsg:   execErr.Error(),
		})
		return nil, execErr
	}

	r.mu.Lock()
	if res.Visual != nil {
		r.visual = mergeVisualArtifacts(r.visual, res.Visual)
	}
	if res.Html != nil {
		r.html = res.Html
	}
	if res.McpApp != nil {
		r.mcpApp = res.McpApp
	}
	r.mu.Unlock()

	// A script that asked for data gets the typed result even when the tool
	// reports failure, so a non-zero exit code is a value it can inspect.
	wantsData, _ := args["data"].(bool)
	useData := wantsData && res.Data != nil

	if res.IsError && !useData {
		errMsg := formatContentString(res.Content)
		r.recordTrace(CallTrace{
			Tool:     toolName,
			Summary:  summary,
			Duration: dur,
			IsError:  true,
			ErrMsg:   errMsg,
		})
		return nil, errors.New(errMsg)
	}

	trace := CallTrace{Tool: toolName, Summary: summary, Duration: dur, IsError: res.IsError}
	if res.IsError {
		trace.ErrMsg = formatContentString(res.Content)
	}
	r.recordTrace(trace)

	var unwrapped any
	if useData {
		unwrapped = res.Data
	} else if raw, _ := input["raw"].(bool); raw && toolName == "readFile" {
		// A raw read must come back byte-for-byte; auto-parsing JSON text
		// would reformat package.json and friends.
		unwrapped = formatContentString(res.Content)
	} else {
		unwrapped = unwrapContent(res.Content)
	}
	raw, marshalErr := json.Marshal(unwrapped)
	if marshalErr != nil {
		return nil, fmt.Errorf("marshal tool output: %w", marshalErr)
	}

	return &jskernel.Result{StructuredContent: raw}, nil
}

// toolNameError explains an unreachable tool name and names the one that does
// work. Not a builtin and not registered means the name cannot resolve under
// any spelling, so guessing again is the only failure mode worth preventing.
func toolNameError(name string, available []string) error {
	want := strings.ToLower(name)
	for _, candidate := range available {
		got := strings.ToLower(candidate)
		if strings.Contains(got, want) || strings.Contains(want, got) {
			return fmt.Errorf("%q is not a builtin and not a tool in this run. Harness tools are reached as tools.%s(...) — call tools.%s({...}), or describeTool(%q) for its schema", name, candidate, candidate, candidate)
		}
	}
	return fmt.Errorf("%q is not a builtin and not a tool in this run. listTools() shows every harness tool; those are reached as tools.<name>(...)", name)
}

// registeredTools snapshots the run's live registry for discovery answers.
// Read fresh on every help()/describe() call: capability tools are added
// mid-run, so a cached list would be wrong exactly when it matters.
func (r *Runtime) registeredTools() []registeredTool {
	r.mu.Lock()
	caller := r.caller
	r.mu.Unlock()
	if caller == nil || caller.Registry() == nil {
		return nil
	}
	list := caller.Registry().Tools()
	out := make([]registeredTool, 0, len(list))
	for _, t := range list {
		out = append(out, registeredTool{Name: t.Name(), Description: t.Description()})
	}
	return out
}

func (r *Runtime) searchTools(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	query := strings.ToLower(fmt.Sprint(args["query"]))

	r.mu.Lock()
	caller := r.caller
	r.mu.Unlock()

	var matches []map[string]any
	if caller != nil && caller.Registry() != nil {
		for _, t := range caller.Registry().Tools() {
			name := t.Name()
			desc := t.Description()
			if query == "" || strings.Contains(strings.ToLower(name), query) || strings.Contains(strings.ToLower(desc), query) {
				matches = append(matches, map[string]any{
					"name":        name,
					"description": desc,
				})
			}
		}
	}

	raw, _ := json.Marshal(matches)
	return &jskernel.Result{StructuredContent: raw}, nil
}

func (r *Runtime) describeTool(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	name := fmt.Sprint(args["name"])

	r.mu.Lock()
	caller := r.caller
	r.mu.Unlock()

	if caller == nil || caller.Registry() == nil {
		return nil, fmt.Errorf("tool registry unavailable")
	}

	t, err := caller.Registry().Get(name)
	if err != nil {
		return nil, err
	}

	schema, err := tools.SchemaMap(t)
	if err != nil {
		return nil, err
	}

	payload := map[string]any{
		"name":        t.Name(),
		"description": t.Description(),
		"parameters":  schema,
	}

	if md, ok := t.(tools.MethodDescriptor); ok {
		payload["methods"] = md.Methods()
	}

	raw, _ := json.Marshal(payload)
	return &jskernel.Result{StructuredContent: raw}, nil
}

func (r *Runtime) setStore(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	key := fmt.Sprint(args["key"])
	val := args["value"]

	r.mu.Lock()
	r.store[key] = val
	r.mu.Unlock()

	raw, _ := json.Marshal(true)
	return &jskernel.Result{StructuredContent: raw}, nil
}

func (r *Runtime) getStore(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	key := fmt.Sprint(args["key"])

	r.mu.Lock()
	val := r.store[key]
	r.mu.Unlock()

	raw, _ := json.Marshal(val)
	return &jskernel.Result{StructuredContent: raw}, nil
}

func unwrapContent(content any) any {
	if parts, ok := content.([]map[string]any); ok && len(parts) == 1 {
		if parts[0]["type"] == "text" {
			text, _ := parts[0]["text"].(string)
			trimmed := strings.TrimSpace(text)
			if (strings.HasPrefix(trimmed, "{") && strings.HasSuffix(trimmed, "}")) ||
				(strings.HasPrefix(trimmed, "[") && strings.HasSuffix(trimmed, "]")) {
				var parsed any
				if err := json.Unmarshal([]byte(trimmed), &parsed); err == nil && parsed != nil {
					return parsed
				}
			}
			return text
		}
	}
	if str, ok := content.(string); ok {
		trimmed := strings.TrimSpace(str)
		if (strings.HasPrefix(trimmed, "{") && strings.HasSuffix(trimmed, "}")) ||
			(strings.HasPrefix(trimmed, "[") && strings.HasSuffix(trimmed, "]")) {
			var parsed any
			if err := json.Unmarshal([]byte(trimmed), &parsed); err == nil && parsed != nil {
				return parsed
			}
		}
	}
	return content
}

func formatContentString(content any) string {
	if str, ok := content.(string); ok {
		return str
	}
	if parts, ok := content.([]map[string]any); ok && len(parts) > 0 {
		var sb strings.Builder
		for i, part := range parts {
			if i > 0 {
				sb.WriteString("\n")
			}
			if text, ok := part["text"].(string); ok {
				sb.WriteString(text)
			}
		}
		return sb.String()
	}
	raw, err := json.Marshal(content)
	if err == nil {
		return string(raw)
	}
	return fmt.Sprint(content)
}

// contentParts keeps jskernel's text and image parts intact. Flattening them
// to a string would lose screenshots returned by nested tools such as
// computer use, and would leave the provider with base64 text instead of an
// image block.
func contentParts(value any) []map[string]any {
	parts, ok := value.([]map[string]any)
	if !ok {
		if value == nil {
			return nil
		}
		return []map[string]any{{"type": "text", "text": unwrapResultText(fmt.Sprint(value))}}
	}
	out := make([]map[string]any, 0, len(parts))
	for _, part := range parts {
		copied := make(map[string]any, len(part))
		for key, value := range part {
			copied[key] = value
		}
		if text, ok := copied["text"].(string); ok {
			copied["text"] = unwrapResultText(text)
		}
		out = append(out, copied)
	}
	return out
}

// unwrapResultText removes the JavaScript kernel's text wrapper and any
// JSON.stringify the script added on top of a tool's own JSON text.
func unwrapResultText(text string) string {
	return tools.UnwrapJSONString(tools.UnwrapJSONString(text))
}

func innerCalls(traces []CallTrace) []tools.InnerCall {
	out := make([]tools.InnerCall, 0, len(traces))
	for _, tr := range traces {
		out = append(out, tools.InnerCall{Tool: tr.Tool, Summary: tr.Summary, IsError: tr.IsError})
	}
	return out
}

func formatTraces(traces []CallTrace) string {
	if len(traces) == 0 {
		return ""
	}
	lines := make([]string, 0, len(traces)+2)
	lines = append(lines, fmt.Sprintf("--- Calls (%d) ---", len(traces)))
	for _, tr := range traces {
		durStr := fmt.Sprintf("%dms", tr.Duration.Milliseconds())
		if tr.IsError {
			errPreview := tr.ErrMsg
			if len(errPreview) > 60 {
				errPreview = errPreview[:57] + "..."
			}
			lines = append(lines, fmt.Sprintf("✗ %s (%s) — %s", tr.Summary, durStr, errPreview))
		} else {
			lines = append(lines, fmt.Sprintf("✓ %s (%s)", tr.Summary, durStr))
		}
	}
	return strings.Join(lines, "\n")
}

func generateCallID() string {
	b := make([]byte, 8)
	_, _ = rand.Read(b)
	return "call_" + hex.EncodeToString(b)
}
