// The computer-use JavaScript runtime: one persistent interpreter per chat
// session with a preinstalled `cua` object.
//
// Instead of registering every driver tool as a harness tool (56 schemas,
// ~28K tokens re-sent on every turn), the model gets two tools — `computer`
// to run code and `computer_reset` to clear state — and the whole driver API
// as callable methods documented once in the /computer-use skill. The
// per-turn schema cost stays flat no matter how many methods the driver
// grows; API knowledge is read once, not re-sent as definitions.
//
// Evaluation, print collection, completion rendering, timeouts and interrupts
// live in internal/services/jskernel, shared with the console control-plane
// kernel. This file owns only what is computer-use specific: resolving
// element ids, waiting for a launched window, and adapting driver results to
// the kernel's result shape.
package cua

import (
	"context"
	"errors"
	"fmt"
	"os"
	"sort"
	"strings"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
)

// JSCaller is what the runtime drives: one tool call by name. Satisfied by
// *Driver; fakes satisfy it in tests so no native library is needed.
type JSCaller interface {
	Call(ctx context.Context, name string, args map[string]any) (*ToolResult, error)
	ListTools() ([]ToolDef, error)
}

// JSRuntime is one persistent JavaScript interpreter with a preinstalled
// `cua` object: one session's kernel, where variables and bindings survive
// between evaluations until reset. Exported so tests and the CLI can drive it
// without a chat session; the agent path goes through Manager, which owns
// one per session.
type JSRuntime struct {
	kernel              *jskernel.Runtime
	caller              JSCaller
	captures            captureStore
	revisionsBySnapshot map[string]int64
}

// NewJSRuntime builds a runtime and installs print plus the cua object from
// the live inventory, so new driver methods appear with no Console release.
func NewJSRuntime(caller JSCaller) (*JSRuntime, error) {
	r := &JSRuntime{caller: caller, revisionsBySnapshot: map[string]int64{}}
	defs, err := caller.ListTools()
	if err != nil {
		return nil, err
	}
	methods := make([]jskernel.Method, 0, len(defs))
	for _, def := range defs {
		name := def.Name
		if name == "" {
			continue
		}
		methods = append(methods, jskernel.Method{
			Name: name,
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				return r.callDriver(ctx, name, args)
			},
		})
	}
	methods = append(methods,
		jskernel.Method{Name: "list_tools", Call: r.listTools},
		jskernel.Method{Name: "tool_schema", Call: r.toolSchema},
		jskernel.Method{Name: "describe", Call: r.describe},
		jskernel.Method{Name: "help", Call: r.help},
		jskernel.Method{Name: "diff_captures", Call: r.diffCapturesMethod},
	)
	kernel, err := jskernel.New(jskernel.Options{
		Root:             "cua",
		InterruptMessage: "computer stopped; action completion is unknown. Inspect fresh state before retrying.",
	}, methods)
	if err != nil {
		return nil, err
	}
	r.kernel = kernel
	return r, nil
}

// Eval runs code and converts the outcome to harness content parts.
func (r *JSRuntime) Eval(ctx context.Context, code string, timeout time.Duration) (any, error) {
	out, err := r.kernel.Eval(ctx, code, timeout)
	if err != nil {
		// The kernel reports model-visible failures through its own error
		// type so it can stay independent of the tool framework. Convert at
		// this boundary, where the tool contract lives.
		var kernelErr *jskernel.Error
		if errors.As(err, &kernelErr) {
			return nil, tools.NewToolError("%s", kernelErr.Report())
		}
		return nil, err
	}
	return out, nil
}

// list_tools exposes the installed driver's live inventory to scripts, so the
// model can discover method names and arguments without stale hand-written docs.
func (r *JSRuntime) listTools(ctx context.Context, _ map[string]any) (*jskernel.Result, error) {
	defs, err := r.caller.ListTools()
	if err != nil {
		return nil, err
	}
	out := make([]map[string]any, 0, len(defs))
	for _, def := range defs {
		out = append(out, map[string]any{
			"name":        def.Name,
			"description": def.Description,
			"inputSchema": decodeSchema(def.InputSchema),
		})
	}
	return structuredResult(map[string]any{"tools": out})
}

// tool_schema returns one method's exact input schema from the live driver.
func (r *JSRuntime) toolSchema(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	name, _ := args["name"].(string)
	if name == "" {
		return nil, jskernel.Errorf("tool_schema needs a name")
	}
	defs, err := r.caller.ListTools()
	if err != nil {
		return nil, err
	}
	for _, def := range defs {
		if def.Name == name {
			return structuredResult(map[string]any{
				"name":        def.Name,
				"description": def.Description,
				"inputSchema": decodeSchema(def.InputSchema),
			})
		}
	}
	return nil, jskernel.Errorf("unknown Cua Driver tool %q", name)
}

// describe returns one method's contract in the same shape console.describe
// and browser.describe use: name, description, typed args with required and
// doc, and an example. The shape is built from the driver's JSON Schema.
func (r *JSRuntime) describe(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	name, _ := args["name"].(string)
	if name == "" {
		return nil, jskernel.Errorf("cua.describe needs a name; call cua.help({query}) to find one")
	}
	def, err := r.findDef(name)
	if err != nil {
		return nil, err
	}
	return structuredResult(map[string]any{
		"name":        def.Name,
		"description": def.Description,
		"args":        schemaArgs(def.InputSchema),
	})
}

// help lists driver methods matching every word of a query, name hits first,
// the way console.help and browser.help do. A bare call lists everything.
func (r *JSRuntime) help(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	query, _ := args["query"].(string)
	defs, err := r.caller.ListTools()
	if err != nil {
		return nil, err
	}
	type scored struct {
		name  string
		desc  string
		score int
	}
	var hits []scored
	for _, def := range defs {
		score := helpScore(def, query)
		if score == 0 {
			continue
		}
		hits = append(hits, scored{name: def.Name, desc: def.Description, score: score})
	}
	sort.SliceStable(hits, func(i, j int) bool { return hits[i].score > hits[j].score })
	if query != "" && len(hits) > 15 {
		hits = hits[:15]
	}
	out := make([]map[string]any, 0, len(hits))
	for _, h := range hits {
		out = append(out, map[string]any{"name": h.name, "description": h.desc})
	}
	return structuredResult(map[string]any{"matches": out})
}

func (r *JSRuntime) findDef(name string) (driverDef, error) {
	defs, err := r.caller.ListTools()
	if err != nil {
		return driverDef{}, err
	}
	for _, def := range defs {
		if def.Name == name {
			return driverDef{Name: def.Name, Description: def.Description, InputSchema: def.InputSchema}, nil
		}
	}
	return driverDef{}, jskernel.Errorf("unknown Cua Driver method %q; call cua.help({query}) to find it", name)
}

type driverDef struct {
	Name        string
	Description string
	InputSchema json.RawMessage
}

func helpScore(def ToolDef, query string) int {
	words := strings.Fields(strings.ToLower(query))
	if len(words) == 0 {
		return 1
	}
	name := strings.ToLower(def.Name)
	desc := strings.ToLower(def.Description)
	score := 0
	for _, w := range words {
		switch {
		case strings.Contains(name, w):
			score += 3
		case strings.Contains(desc, w):
			score++
		default:
			return 0
		}
	}
	return score
}

// schemaArgs flattens a JSON Schema object into the args list console and
// browser describe return. Properties are sorted so the output is stable.
func schemaArgs(raw json.RawMessage) []map[string]any {
	var schema struct {
		Properties map[string]struct {
			Type        any    `json:"type"`
			Description string `json:"description"`
		} `json:"properties"`
		Required []string `json:"required"`
	}
	if len(raw) == 0 || json.Unmarshal(raw, &schema) != nil {
		return []map[string]any{}
	}
	required := make(map[string]bool, len(schema.Required))
	for _, n := range schema.Required {
		required[n] = true
	}
	names := make([]string, 0, len(schema.Properties))
	for n := range schema.Properties {
		names = append(names, n)
	}
	sort.Strings(names)
	out := make([]map[string]any, 0, len(names))
	for _, n := range names {
		p := schema.Properties[n]
		out = append(out, map[string]any{
			"name":     n,
			"type":     schemaTypeName(p.Type),
			"required": required[n],
			"doc":      p.Description,
		})
	}
	return out
}

func schemaTypeName(t any) string {
	switch v := t.(type) {
	case string:
		return v
	case []any:
		parts := make([]string, 0, len(v))
		for _, item := range v {
			if s, ok := item.(string); ok {
				parts = append(parts, s)
			}
		}
		return strings.Join(parts, "|")
	}
	return ""
}

func decodeSchema(raw json.RawMessage) any {
	if len(raw) == 0 {
		return nil
	}
	var out any
	if err := json.Unmarshal(raw, &out); err != nil {
		return string(raw)
	}
	return out
}

func structuredResult(value any) (*jskernel.Result, error) {
	raw, err := json.Marshal(value)
	if err != nil {
		return nil, err
	}
	return &jskernel.Result{StructuredContent: raw}, nil
}

// revisionMethods are the driver actions that accept ui_tree_revision: the
// driver refuses them with stale_revision when the window tree changed
// since the read they were planned from.
var revisionMethods = map[string]bool{
	"click": true, "double_click": true, "right_click": true, "drag": true,
	"type_text": true, "set_value": true, "press_key": true, "hotkey": true, "scroll": true,
}

// attachTreeRevision fills ui_tree_revision from this session's own reads
// when the script did not pass one: the element_id resolution's snapshot,
// or the get_window_state read that minted the element_token being acted
// on. An explicit value always wins — passing a wrong one is how a caller
// asks the driver to prove the window has not changed.
func (r *JSRuntime) attachTreeRevision(name string, args map[string]any, resolved *resolvedElement) {
	if !revisionMethods[name] {
		return
	}
	if value, present := args["ui_tree_revision"]; present && value != nil {
		return
	}
	if resolved != nil && resolved.hasRevision {
		args["ui_tree_revision"] = resolved.revision
		return
	}
	token, _ := args["element_token"].(string)
	snapshotID, _, found := strings.Cut(token, ":")
	if !found {
		return
	}
	if revision, ok := r.revisionsBySnapshot[snapshotID]; ok {
		args["ui_tree_revision"] = revision
	}
}

// recordTreeRevision remembers the revision of each successful
// get_window_state read in this session, keyed by its snapshot_id, so a
// later token action can be guarded by attachTreeRevision.
func (r *JSRuntime) recordTreeRevision(name string, result *ToolResult) {
	if name != "get_window_state" || result == nil || result.IsError {
		return
	}
	var read struct {
		SnapshotID string `json:"snapshot_id"`
		Revision   *int64 `json:"ui_tree_revision"`
	}
	if len(result.StructuredContent) == 0 || json.Unmarshal(result.StructuredContent, &read) != nil {
		return
	}
	if read.SnapshotID == "" || read.Revision == nil {
		return
	}
	if r.revisionsBySnapshot == nil {
		r.revisionsBySnapshot = map[string]int64{}
	}
	r.revisionsBySnapshot[read.SnapshotID] = *read.Revision
}

// callDriver is every cua.* method: fix up the arguments, call the driver, and
// translate the result. Driver failures throw as JavaScript errors so the model
// sees the driver's own message and can react, rather than getting a harness
// abort.
func (r *JSRuntime) callDriver(ctx context.Context, name string, args map[string]any) (*jskernel.Result, error) {
	// element_id is ours, not the driver's: resolve it to a fresh token now
	// (the wire inputs deny unknown fields, so it must never be forwarded).
	var resolved *resolvedElement
	if _, ok := args["element_id"]; ok {
		var err error
		resolved, err = r.resolveElementArg(ctx, name, args)
		if err != nil {
			return nil, err
		}
	}
	// wait_timeout_ms tunes only the launch wait below; strip it for the same
	// reason.
	waitTimeoutMs := 0
	if rawTimeout, ok := args["wait_timeout_ms"]; ok {
		delete(args, "wait_timeout_ms")
		if timeout, ok := toInt64(rawTimeout); ok && timeout > 0 {
			waitTimeoutMs = int(timeout)
		}
	}
	r.attachTreeRevision(name, args, resolved)
	if err := r.requireFreshCapture(name, args); err != nil {
		return nil, err
	}
	result, err := r.caller.Call(ctx, name, args)
	if err != nil {
		return nil, fmt.Errorf("cua.%s failed: %w", name, err)
	}
	r.recordTreeRevision(name, result)
	capture, err := r.recordCapture(name, args, result)
	if err != nil {
		return nil, err
	}
	out := kernelResult(result)
	if capture != nil {
		out.Content = append(out.Content, jskernel.Part{Type: "text", Text: capture.id})
	}
	if isCoordinateAction(name, args) && !result.IsError {
		out.Content = append(out.Content, jskernel.Part{Type: "text", Text: coordinateActionNote})
	}
	if resolved != nil && resolved.note != "" && !result.IsError {
		// Confirm what was actually touched: the id requested, the row it
		// landed on, and the role and label the tree displayed. Only for
		// successful acts — a failed call has nothing to confirm — and only
		// for the element_id path, which is the only one that resolved
		// anything.
		out.Content = append(out.Content, jskernel.Part{Type: "text", Text: resolved.note})
	}
	if name == "launch_app" {
		if note := r.waitLaunchWindow(ctx, args, result, waitTimeoutMs); note != "" {
			out.Content = append(out.Content, jskernel.Part{Type: "text", Text: note})
		}
	}
	return out, nil
}

// coordinateActionNote is appended to every accepted coordinate action. The
// driver accepting a click says nothing about what the screen now shows, and a
// session once reported success from a two-byte change in a PNG's size.
var coordinateActionNote = "Accepted, which is not the same as having an effect. " +
	"Capture the same window again and compare with diff_captures(before, after) before reporting what changed; " +
	"if the pictures are identical, the action did nothing."

// coordinateMethods act at a point or along a gesture rather than on an
// element, so they are the ones a geometry guess can silently miss.
var coordinateMethods = map[string]bool{
	"click":        true,
	"double_click": true,
	"right_click":  true,
	"drag":         true,
	"move_cursor":  true,
	"scroll":       true,
}

// coordinateKeys are the argument names a point-addressed action carries.
var coordinateKeys = []string{"x", "y", "from_x", "from_y", "to_x", "to_y"}

// isCoordinateAction reports whether one call addresses the screen by pixel
// rather than by element.
func isCoordinateAction(name string, args map[string]any) bool {
	if !coordinateMethods[name] {
		return false
	}
	for _, key := range coordinateKeys {
		if _, ok := args[key]; ok {
			return true
		}
	}
	return false
}

// requireFreshCapture refuses a coordinate action that names no capture, or a
// capture that is no longer the latest one. Clicking from window geometry or
// from a stale screenshot is the failure this prevents; the fix is one
// observe call, so the refusal says so instead of just failing.
func (r *JSRuntime) requireFreshCapture(name string, args map[string]any) error {
	if !isCoordinateAction(name, args) {
		return nil
	}
	raw, ok := args["capture_id"]
	if ok {
		delete(args, "capture_id")
	}
	id, _ := raw.(string)
	if id == "" {
		latest := r.captures.latest()
		where := "Capture the window first (get_window_state or get_desktop_state) and pass its capture_id"
		if latest != nil {
			where = "Reuse the capture you already have by passing its capture_id"
		}
		return jskernel.Errorf(
			"cua.%s needs capture_id: coordinates only mean something against the screenshot they were measured from, and window geometry or a guessed position is not evidence of anything. %s. Captures available: %s",
			name, where, strings.Join(r.captures.ids(), ", "))
	}
	capture, found := r.captures.get(id)
	if !found {
		return jskernel.Errorf(
			"cua.%s was given capture_id %q, which this session never issued. Captures available: %s. Capture the window with get_window_state and use the id it returns.",
			name, id, strings.Join(r.captures.ids(), ", "))
	}
	if latest := r.captures.latest(); latest != nil && latest.id != capture.id {
		return jskernel.Errorf(
			"cua.%s was given capture_id %q but %q is newer: acting from an out-of-date screenshot means acting on where things used to be. Re-read the newest capture and use %q, or capture the window again.",
			name, capture.id, latest.id, latest.id)
	}
	return nil
}

// recordCapture remembers the screenshot a state read returned, so later
// actions can name it and a later diff can compare against it. A capture
// written to a file instead of returned inline is read back, because
// screenshot_out_file exists for models that want the bytes on disk and the
// picture still has to be comparable.
func (r *JSRuntime) recordCapture(name string, args map[string]any, result *ToolResult) (*capture, error) {
	if result == nil || result.IsError {
		return nil, nil
	}
	mime, data := captureImage(result)
	if len(data) == 0 {
		if path, _ := args["screenshot_out_file"].(string); path != "" {
			raw, err := os.ReadFile(path)
			if err != nil {
				return nil, jskernel.Errorf("cua.%s wrote %s but it could not be read back (%v); without the pixels nothing can be compared or acted on by capture_id", name, path, err)
			}
			mime, data = "image/png", raw
		}
	}
	if len(data) == 0 {
		return nil, nil
	}
	pid, _ := toInt64(args["pid"])
	windowID, _ := toInt64(args["window_id"])
	return r.captures.record(pid, windowID, mime, data), nil
}

// captureImage returns the first image part of a driver result.
func captureImage(result *ToolResult) (string, []byte) {
	for _, part := range result.Content {
		if part.Type != "image" || len(part.Data) == 0 {
			continue
		}
		mime := part.MIMEType
		if mime == "" {
			mime = "image/png"
		}
		return mime, part.Data
	}
	return "", nil
}

// diffCapturesMethod implements cua.diff_captures(before, after). Both
// arguments may be omitted, in which case the last two captures are compared,
// which is exactly the observe → act → observe loop.
func (r *JSRuntime) diffCapturesMethod(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	beforeID, _ := args["before"].(string)
	afterID, _ := args["after"].(string)
	ring := r.captures.ring
	if beforeID == "" && afterID == "" {
		if len(ring) < 2 {
			return nil, jskernel.Errorf("diff_captures needs two captures and this session has %d. Capture the window, act, then capture again.", len(ring))
		}
		beforeID = ring[len(ring)-2].id
		afterID = ring[len(ring)-1].id
	}
	if beforeID == "" || afterID == "" {
		return nil, jskernel.Errorf("diff_captures needs both a before and an after capture; pass before and after, or neither to compare the last two. Captures available: %s", strings.Join(r.captures.ids(), ", "))
	}
	before, ok := r.captures.get(beforeID)
	if !ok {
		return nil, jskernel.Errorf("unknown capture %q; captures available: %s", beforeID, strings.Join(r.captures.ids(), ", "))
	}
	after, ok := r.captures.get(afterID)
	if !ok {
		return nil, jskernel.Errorf("unknown capture %q; captures available: %s", afterID, strings.Join(r.captures.ids(), ", "))
	}
	result, err := diffCaptures(before, after)
	if err != nil {
		return nil, jskernel.Errorf("%s", err.Error())
	}
	return structuredResult(result)
}

// kernelResult adapts a driver result to the kernel's content-part shape. The
// model gets whichever of PNG and JPEG is smaller, at the same size in pixels:
// coordinates are measured on it. diff_captures keeps the driver's PNG.
func kernelResult(result *ToolResult) *jskernel.Result {
	if result == nil {
		return &jskernel.Result{}
	}
	out := &jskernel.Result{StructuredContent: result.StructuredContent, IsError: result.IsError}
	for _, part := range result.Content {
		if part.Type == "image" {
			part.Data, part.MIMEType = imageutil.Smaller(part.Data, part.MIMEType)
		}
		out.Content = append(out.Content, jskernel.Part{
			Type: part.Type, Text: part.Text, Data: part.Data, MIMEType: part.MIMEType,
		})
	}
	return out
}
