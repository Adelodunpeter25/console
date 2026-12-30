package codemode

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"fmt"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"runtime/debug"
	"slices"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/mcp"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/secrets"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Caller executes tool calls and exposes the tool registry.
type Caller interface {
	Execute(ctx context.Context, call tools.ToolCall) (tools.ToolResult, error)
	Registry() *tools.Registry
}

// serverCaller is a Caller whose calls can also run on other servers. Servers
// is nil when there are none.
type serverCaller interface {
	Servers() tools.ServerCalls
}

// CallTrace records one tool execution inside a script.
type CallTrace struct {
	Tool    string
	Summary string
	// Server names where it ran, when that was not here.
	Server   string
	Duration time.Duration
	IsError  bool
	ErrMsg   string
	// media is what the tool returned for the model to see.
	media []map[string]any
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
	media  []map[string]any
	evals  int
	// running numbers the evaluation that holds the kernel.
	running int
	// untracked is set once a script had an await that cannot be followed, whose
	// functions later scripts may call.
	untracked bool
	// withServers is set when the kernel was built with other servers in it.
	withServers bool
	// notice is prepended to the next result.
	notice string
}

// Options configures optional capabilities installed in the REPL.
type Options struct {
	// MCP supplies the manager backing the mcp.* namespace, resolved on
	// every call so runtimes cached before the manager was attached
	// still reach it.
	MCP func() *mcp.Manager
	// Mode supplies the run's current approval mode for MCP tier checks.
	Mode func() permissions.Mode
	// SessionID names the folder oversized results are saved in.
	SessionID string
}

// NewRuntime builds and initializes a persistent codemode interpreter.
func NewRuntime(caller Caller, opts Options) (*Runtime, error) {
	r := &Runtime{
		caller: caller,
		opts:   opts,
		store:  make(map[string]any),
	}
	withServers := remote.Enabled()
	kernel, err := r.newKernel(withServers)
	if err != nil {
		return nil, err
	}
	r.kernel, r.withServers = kernel, withServers
	return r, nil
}

// newKernel builds an interpreter whose methods are bound to r. Reset must go
// through it too: a kernel bound to any other Runtime would never see r's
// later SetCaller calls and would keep running with a past turn's permissions.
func (r *Runtime) newKernel(withServers bool) (*jskernel.Runtime, error) {
	methods := (&mcpBridge{manager: r.opts.MCP, mode: r.mcpMode, onApp: r.setMcpApp}).methods()
	if withServers {
		for i := range methods {
			methods[i].Call = r.mcpAnywhere(methods[i])
		}
	}
	methods = append(methods, []jskernel.Method{
		{Name: "call",
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				return r.dispatchCall(ctx, args)
			},
		},
		{Name: "callAll", Call: r.callAll},
		{Name: "evalID", Call: r.evalNumber},
		{Name: "canFollow", Call: r.canFollow},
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
				return helpHandler(args, r.registeredTools(), r.builtins())
			},
		},
		{
			Name: "describe",
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				return r.describe(ctx, args)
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
		RawStrings:   true,
		MaxImages:    maxResultImages,
		Redact:       secrets.Redact,
		Spill: func(text string) (string, error) {
			return utils.SpillFile(utils.SpillDir(r.opts.SessionID), "code", ".result.log", text)
		},
		OnEval: func() {
			r.mu.Lock()
			r.running++
			r.mu.Unlock()
		},
	}
	if withServers {
		kernelOpts.TrackAwaits = true
		kernelOpts.Untracked = func() {
			r.mu.Lock()
			r.untracked = true
			r.mu.Unlock()
		}
	}

	kernel, err := jskernel.New(kernelOpts, methods)
	if err != nil {
		return nil, err
	}
	if withServers {
		if err := kernel.RunInitScript(remoteToolsScript()); err != nil {
			return nil, fmt.Errorf("codemode bootstrap failed: %w", err)
		}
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

// ReleaseCaller lets go of a finished run, whose tools, hub and replay frames
// the runtime would otherwise keep alive until the session's next run. The
// runtime and its variables stay, and a newer run's caller is left alone.
func (r *Runtime) ReleaseCaller(caller Caller) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.caller == caller {
		r.caller = nil
	}
}

// WarnIfNew tells the model on its next call that earlier variables are gone.
// The caller uses it when the conversation holds earlier scripts: their REPL
// was then dropped by a server restart or to make room for other sessions.
func (r *Runtime) WarnIfNew() {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.evals == 0 {
		r.notice = "[The REPL was restarted since your last script: variables and store() values from earlier calls are gone.]"
	}
}

// Fresh reports whether no script has run in this REPL yet, so the caller can
// warn the model in the request tail, before it writes a script that assumes
// state from an earlier REPL. The caller uses it when the conversation holds
// earlier scripts.
func (r *Runtime) Fresh() bool {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.evals == 0
}

// Reset clears session-scoped store variables and rebuilds the kernel.
func (r *Runtime) Reset() error {
	withServers := remote.Enabled()
	kernel, err := r.newKernel(withServers)
	if err != nil {
		return err
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	r.store = make(map[string]any)
	r.traces = nil
	r.notice = ""
	r.untracked = false
	r.kernel, r.withServers = kernel, withServers
	return nil
}

// followFeature rebuilds a kernel that holds nothing yet when working on other
// servers was turned on or off since. One in use stays as it is, since a new one
// would lose its variables.
func (r *Runtime) followFeature() {
	r.mu.Lock()
	stale := r.evals == 0 && r.withServers != remote.Enabled()
	r.mu.Unlock()
	if !stale {
		return
	}
	withServers := remote.Enabled()
	kernel, err := r.newKernel(withServers)
	if err != nil {
		slog.Error("failed to rebuild codemode runtime", "error", err)
		return
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.evals == 0 {
		r.kernel, r.withServers = kernel, withServers
	}
}

// LacksServers reports whether working on other servers was turned on too late
// for this REPL, which needs a reset to have it.
func (r *Runtime) LacksServers() bool {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.evals > 0 && !r.withServers && remote.Enabled()
}

// Eval executes JavaScript code against the persistent session kernel.
func (r *Runtime) Eval(ctx context.Context, code string, timeout time.Duration) (any, error) {
	r.followFeature()
	r.mu.Lock()
	r.traces = nil
	r.visual = nil
	r.html = nil
	r.mcpApp = nil
	r.media = nil
	r.evals++
	kernel := r.kernel
	notice := r.notice
	r.notice = ""
	r.mu.Unlock()

	res, evalErr := kernel.Eval(ctx, code, timeout)

	r.mu.Lock()
	traces := make([]CallTrace, len(r.traces))
	copy(traces, r.traces)
	capturedVisual := r.visual
	capturedHtml := r.html
	capturedMcpApp := r.mcpApp
	media := r.media
	r.mu.Unlock()

	traceText := formatTraces(traces, evalErr != nil)

	if evalErr != nil {
		msg := evalErr.Error()
		var kernelErr *jskernel.Error
		if errors.As(evalErr, &kernelErr) {
			msg = kernelErr.Report()
		}
		if strings.Contains(msg, " is not defined") && strings.Contains(msg, "ReferenceError") {
			msg += "\n[Variables exist only if the script that declared them ran to its first error: a script that failed to parse defined nothing. Declare it again, or inline the value.]"
		}
		if notice != "" {
			msg = notice + "\n\n" + msg
		}
		if traceText != "" {
			msg += "\n\n" + traceText
		}
		return tools.Envelope{Content: msg, IsError: true, Calls: innerCalls(traces)}, nil
	}

	content := attachMedia(contentParts(res), media)
	if traceText != "" {
		content = append(content, map[string]any{"type": "text", "text": traceText})
	}
	if notice != "" {
		content = append([]map[string]any{{"type": "text", "text": notice}}, content...)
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

// evalNumber identifies the running evaluation to the bootstrap script, which
// drops calls that an interrupted one left queued.
func (r *Runtime) evalNumber(context.Context, map[string]any) (*jskernel.Result, error) {
	r.mu.Lock()
	raw, _ := json.Marshal(r.running)
	r.mu.Unlock()
	return &jskernel.Result{StructuredContent: raw}, nil
}

// canFollow reports whether server blocks can tell apart the code that runs.
func (r *Runtime) canFollow(context.Context, map[string]any) (*jskernel.Result, error) {
	if !remote.Enabled() {
		return nil, remote.ErrOff
	}
	r.mu.Lock()
	raw, _ := json.Marshal(!r.untracked)
	r.mu.Unlock()
	return &jskernel.Result{StructuredContent: raw}, nil
}

func (r *Runtime) recordTrace(trace CallTrace) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.traces = append(r.traces, trace)
	r.media = append(r.media, trace.media...)
}

func (r *Runtime) dispatchCall(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	result, trace, err := r.runCall(ctx, args)
	if trace != nil {
		r.recordTrace(*trace)
	}
	return result, err
}

const (
	// maxParallelCalls bounds the calls of one batch that run at once.
	maxParallelCalls = 8
	// maxParallelCommands is lower because every running command takes one of
	// the job manager's few slots, which all sessions share.
	maxParallelCommands = 4
)

// callAll runs a batch of calls side by side and returns one {value} or
// {error} per call, in the order given. The interpreter waits in here, so no
// goroutine ever touches it.
func (r *Runtime) callAll(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	calls, _ := args["calls"].([]any)
	outcomes := make([]map[string]any, len(calls))
	traces := make([]*CallTrace, len(calls))
	slots := make(chan struct{}, maxParallelCalls)
	commands := make(chan struct{}, maxParallelCommands)
	var wg sync.WaitGroup
	for i, item := range calls {
		call, _ := item.(map[string]any)
		wg.Add(1)
		go func() {
			defer wg.Done()
			// A panic outside the interpreter's goroutine would take the whole
			// server down.
			defer func() {
				if p := recover(); p != nil {
					slog.Error("tool panicked in a parallel call", "panic", p, "stack", string(debug.Stack()))
					outcomes[i] = map[string]any{"error": fmt.Sprintf("tool crashed: %v", p)}
				}
			}()
			if call["tool"] == "bash" {
				commands <- struct{}{}
				defer func() { <-commands }()
			}
			slots <- struct{}{}
			defer func() { <-slots }()
			result, trace, err := r.runCall(ctx, call)
			traces[i] = trace
			if err != nil {
				outcomes[i] = map[string]any{"error": err.Error()}
				return
			}
			outcomes[i] = map[string]any{"value": result.StructuredContent}
		}()
	}
	wg.Wait()
	for _, trace := range traces {
		if trace != nil {
			r.recordTrace(*trace)
		}
	}
	raw, err := json.Marshal(outcomes)
	if err != nil {
		return nil, fmt.Errorf("marshal parallel results: %w", err)
	}
	return &jskernel.Result{StructuredContent: raw}, nil
}

// runCall executes one tool call. trace is nil when nothing was executed.
func (r *Runtime) runCall(ctx context.Context, args map[string]any) (result *jskernel.Result, trace *CallTrace, err error) {
	toolName, _ := args["tool"].(string)
	if toolName == "" {
		return nil, nil, errors.New("tool name is required")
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
		return nil, nil, errors.New("tool caller not available")
	}

	servers := serversOf(caller)
	switch toolName {
	case "serverUse", "serverCurrent", "serverList":
		return switchServer(ctx, servers, toolName, input)
	}
	asked, _ := args["server"].(string)
	method, _ := args["method"].(string)
	if toolName == "bashJob" && asked == "" && servers != nil {
		id, _ := input["jobId"].(string)
		asked = servers.JobServer(id)
	}
	on, err := placeCall(servers, asked, toolName, method)
	if err == nil {
		err = sessionPlace(servers, asked, toolName, method, args["args"])
	}
	if err != nil {
		return nil, nil, err
	}
	execute := caller.Execute
	if on.server != "" {
		if toolName == "console" {
			if input, err = portInput(method, args["args"]); err != nil {
				return nil, nil, err
			}
			toolName = "serverPort"
		}
		execute = func(ctx context.Context, call tools.ToolCall) (tools.ToolResult, error) {
			return servers.Run(ctx, on.server, call), nil
		}
		summary = on.name + ": " + summary
	}

	rawArgs, err := json.Marshal(input)
	if err != nil {
		return nil, nil, fmt.Errorf("marshal tool input: %w", err)
	}

	// A name that is not in this run's registry cannot be reached by any
	// spelling, so answer with the tool that was probably meant.
	if registry := caller.Registry(); registry != nil && on.server == "" {
		if _, err := registry.Get(toolName); err != nil {
			err = toolNameError(toolName, registry.Names())
			return nil, &CallTrace{Tool: toolName, Summary: summary, IsError: true, ErrMsg: err.Error()}, err
		}
	}

	// A method call on a nested kernel wants the value the method returned.
	if method != "" {
		ctx = jskernel.WithRawValue(ctx)
	}

	switch toolName {
	case "ask", "askMany", "requestFullAccess":
		// The user may take minutes to answer; the script should not pay.
		defer jskernel.PauseTimeout(ctx)()
	}

	id := generateCallID()
	start := time.Now()
	res, execErr := execute(ctx, tools.ToolCall{
		ID:        id,
		Name:      toolName,
		Arguments: rawArgs,
	})
	dur := time.Since(start)

	if execErr != nil {
		return nil, &CallTrace{
			Tool:     toolName,
			Summary:  summary,
			Server:   on.name,
			Duration: dur,
			IsError:  true,
			ErrMsg:   execErr.Error(),
		}, execErr
	}

	if toolName == "bashJob" && input["action"] == "list" && on.server == "" && servers != nil {
		if elsewhere := servers.JobsElsewhere(); elsewhere != "" {
			res.Content = formatContentString(res.Content) + "\n\nStarted on other servers: " + elsewhere + ". bashJob(\"output\", id) shows one."
		}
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
		errMsg := on.explain(formatContentString(res.Content))
		return nil, &CallTrace{
			Tool:     toolName,
			Summary:  summary,
			Server:   on.name,
			Duration: dur,
			IsError:  true,
			ErrMsg:   errMsg,
		}, errors.New(errMsg)
	}

	trace = &CallTrace{Tool: toolName, Summary: summary, Server: on.name, Duration: dur, IsError: res.IsError}
	if res.IsError {
		trace.ErrMsg = formatContentString(res.Content)
	}

	var unwrapped any
	if useData {
		unwrapped = res.Data
		if data, ok := res.Data.(map[string]any); ok && on.server != "" {
			data["server"] = on.name
		}
	} else if value, ok := res.Content.(jskernel.RawValue); ok {
		unwrapped = value.Value
		// The nested kernel returned its value raw, images included; record
		// them as this call media so attachMedia still shows the model an
		// image the script kept but never returned.
		trace.media = jskernel.ImagePartsToContentParts(value.Value, maxResultImages)
	} else if raw, _ := input["raw"].(bool); raw && toolName == "readFile" {
		// A raw read must come back byte-for-byte; auto-parsing JSON text
		// would reformat package.json and friends.
		unwrapped = formatContentString(res.Content)
	} else {
		content, media := splitMedia(res.Content)
		trace.media = media
		unwrapped = unwrapContent(content)
	}
	raw, marshalErr := json.Marshal(unwrapped)
	if marshalErr != nil {
		return nil, trace, fmt.Errorf("marshal tool output: %w", marshalErr)
	}

	return &jskernel.Result{StructuredContent: raw}, trace, nil
}

// toolNameError explains an unreachable tool name and names the one that was
// probably meant.
func toolNameError(name string, available []string) error {
	if name == "computer" {
		return errors.New("computer use is off in this chat. Read its skill with readSkill(\"computer-use\") to switch it on, then call cua.<method>() or tools.computer({code})")
	}
	if near := nearestName(name, available); near != "" {
		return fmt.Errorf("%q is not a tool in this run; did you mean tools.%s(...)? describe(%q) shows its arguments", name, near, "tools."+near)
	}
	return fmt.Errorf("%q is not a tool in this run. listTools() shows every one, reached as tools.<name>(...)", name)
}

// nearestName finds the name a misspelled or partial one was meant to be.
func nearestName(name string, available []string) string {
	// Short names are within a typo of almost anything.
	if len(name) > 3 {
		if near := jskernel.ClosestName(name, available); near != "" {
			return near
		}
	}
	want := strings.ToLower(name)
	for _, candidate := range available {
		got := strings.ToLower(candidate)
		if strings.Contains(got, want) || strings.Contains(want, got) {
			return candidate
		}
	}
	return ""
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
		entry := registeredTool{Name: t.Name(), Description: t.Description()}
		if md, ok := t.(tools.MethodDescriptor); ok {
			entry.Methods = md.Methods()
		}
		out = append(out, entry)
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

// describe implements describe(name) for every name a script can call: a
// builtin or its alias, a tool, or one method of a tool.
func (r *Runtime) describe(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	name, _ := args["name"].(string)
	name = strings.TrimSpace(name)
	if name == "" {
		return nil, fmt.Errorf("describe needs a name, e.g. describe(\"edit\"); call help() to list names")
	}
	if d, ok := findBuiltin(name, r.builtins()); ok {
		return marshalDocs(builtinEntry(d))
	}
	registered := r.registeredTools()
	names := make([]string, 0, len(registered))
	bare := strings.TrimPrefix(name, "tools.")
	for _, t := range registered {
		names = append(names, t.Name)
		if t.Name == bare {
			return r.describeTool(ctx, map[string]any{"name": bare})
		}
		for _, signature := range t.Methods {
			if methodName(signature) == name {
				return marshalDocs(methodEntry(t.Name, signature))
			}
		}
	}
	if near := nearestName(bare, names); near != "" {
		return nil, fmt.Errorf("unknown name %q; did you mean tools.%s? help({query: %q}) searches everything", name, near, bare)
	}
	return nil, fmt.Errorf("unknown name %q; call help({query: %q}) to find it", name, bare)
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

const (
	// maxResultImages caps the images one script result carries; a video sample
	// or a PDF is many images.
	maxResultImages = 16
	// maxUnreturnedImages caps the images attached although the script did not
	// return them: enough to see what it looked at last, without paying for
	// every picture a loop opened.
	maxUnreturnedImages = 2
	// maxResultFiles caps attached PDFs, audio and video, which can be tens of
	// megabytes each.
	maxResultFiles = 4
)

// splitMedia picks out the media a tool returned, so attachMedia can hand it to
// the model whatever the script does with the result. In what the script gets,
// a native file is replaced by a note: a script cannot use its bytes, which
// would only fill the heap.
func splitMedia(content any) (forScript any, media []map[string]any) {
	var items []any
	switch parts := content.(type) {
	case []map[string]any:
		for _, part := range parts {
			items = append(items, part)
		}
	case []any:
		items = parts
	default:
		return content, nil
	}
	out := make([]any, 0, len(items))
	files := 0
	for _, item := range items {
		part, _ := item.(map[string]any)
		switch part["type"] {
		case "image":
			media = append(media, part)
		case "file":
			media = append(media, part)
			files++
			item = map[string]any{"type": "text", "text": fmt.Sprintf("[%v %v is attached to this result for you to read; shown to you only, call showMedia to display it to the user]", part["mimeType"], part["name"])}
		}
		out = append(out, item)
	}
	if files == 0 {
		return content, media
	}
	return out, media
}

// attachMedia adds the files tools returned and the newest images the script
// did not return itself.
func attachMedia(content, media []map[string]any) []map[string]any {
	seen := map[any]bool{}
	for _, part := range content {
		if part["type"] == "image" {
			seen[part["data"]] = true
		}
	}
	images, files := 0, 0
	var added []map[string]any
	for i := len(media) - 1; i >= 0; i-- {
		part := media[i]
		if seen[part["data"]] {
			continue
		}
		if part["type"] == "image" {
			if images++; images > maxUnreturnedImages {
				continue
			}
		} else if files++; files > maxResultFiles {
			continue
		}
		seen[part["data"]] = true
		added = append(added, part)
	}
	slices.Reverse(added)
	shown := 0
	for _, part := range content {
		if part["type"] == "image" {
			shown++
		}
	}
	for _, part := range added {
		if part["type"] == "image" {
			shown++
		}
	}
	if shown > 0 {
		content = append(content, map[string]any{"type": "text", "text": "[image(s) shown to you only; the user cannot see them. Call showMedia to display]"})
	}
	if omitted := files - maxResultFiles; omitted > 0 {
		content = append(content, map[string]any{"type": "text", "text": fmt.Sprintf("[%d earlier file(s) not attached; view at most %d per call]", omitted, maxResultFiles)})
	}
	return append(content, added...)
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

const (
	// maxTraceLines caps the calls listed one by one under a result.
	maxTraceLines = 10
	// slowCall is the duration worth pointing out on its own line.
	slowCall = time.Second
)

// formatTraces summarizes a script's tool calls for the model: one line of
// counts, then only the calls that failed or were slow. A failed script lists
// its last calls instead, since they show how far it got. Clients get the full
// list through Envelope.Calls.
func formatTraces(traces []CallTrace, failed bool) string {
	if len(traces) == 0 {
		return ""
	}
	var total time.Duration
	var order []string
	counts := map[string]int{}
	var listed []CallTrace
	for _, tr := range traces {
		total += tr.Duration
		kind := tr.Tool
		if tr.Server != "" {
			kind += " on " + tr.Server
		}
		if counts[kind] == 0 {
			order = append(order, kind)
		}
		counts[kind]++
		if failed || tr.IsError || tr.Duration >= slowCall {
			listed = append(listed, tr)
		}
	}
	sort.SliceStable(order, func(i, j int) bool { return counts[order[i]] > counts[order[j]] })
	for i, name := range order {
		order[i] = fmt.Sprintf("%d %s", counts[name], name)
	}
	noun := "calls"
	if len(traces) == 1 {
		noun = "call"
	}
	lines := []string{fmt.Sprintf("--- %d %s: %s, %dms ---", len(traces), noun, strings.Join(order, ", "), total.Milliseconds())}
	if hidden := len(listed) - maxTraceLines; hidden > 0 {
		lines = append(lines, fmt.Sprintf("(%d earlier not listed)", hidden))
		listed = listed[hidden:]
	}
	for _, tr := range listed {
		if tr.IsError {
			errPreview := strings.Join(strings.Fields(tr.ErrMsg), " ")
			if len(errPreview) > 60 {
				errPreview = strings.ToValidUTF8(errPreview[:57], "") + "..."
			}
			lines = append(lines, fmt.Sprintf("✗ %s (%dms) — %s", tr.Summary, tr.Duration.Milliseconds(), errPreview))
		} else {
			lines = append(lines, fmt.Sprintf("✓ %s (%dms)", tr.Summary, tr.Duration.Milliseconds()))
		}
	}
	return strings.Join(lines, "\n")
}

func generateCallID() string {
	b := make([]byte, 8)
	_, _ = rand.Read(b)
	return "call_" + hex.EncodeToString(b)
}
