// Package jskernel is the shared JavaScript interpreter behind harness tools
// that expose a method API instead of one schema per operation.
//
// One Runtime is one persistent interpreter: variables and bindings survive
// between evaluations until the runtime is discarded. Methods are installed
// under a single root object and may use dotted names, so an API can group
// methods (console.sessions.read) without one JS object per namespace.
//
// Callers own the method implementations and the limits they pass. The runtime
// owns evaluation, print collection, completion rendering, image extraction,
// timeouts and interrupts, so every caller gets identical failure semantics.
package jskernel

import (
	"context"
	"errors"
	"fmt"
	"github.com/MoeForge/moego/base64"
	"github.com/MoeForge/moego/json"
	"github.com/MoeForge/moego/regexp"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/MoeForge/moejs"
	moejsEngine "github.com/MoeForge/moejs/engine"
	"github.com/MoeForge/moejs/eventloop"
)

// Error is a model-visible runtime failure: bad code, an interrupted
// evaluation, or a refused method call. The runtime stays independent of the
// tool framework; callers that speak its error type convert this at the
// boundary.
type Error struct {
	Msg string
	// Output is what the script printed before it failed.
	Output string
}

func (e *Error) Error() string { return e.Msg }

// Report is the failure as the model should read it: what the script had
// already printed, then the error.
func (e *Error) Report() string {
	if e.Output == "" {
		return e.Msg
	}
	return e.Output + "\n\n" + e.Msg
}

// Errorf builds a model-visible runtime failure.
func Errorf(format string, args ...any) *Error {
	return &Error{Msg: fmt.Sprintf(format, args...)}
}

// Part is one content part a method returns to script code.
type Part struct {
	Type     string // "text" or "image"
	Text     string
	Data     []byte
	MIMEType string
}

// Result is what a method returns to script code. StructuredContent is the
// typed view scripts index directly; it is always rendered as an object, never
// null, so a method's result shape does not change between success and failure.
type Result struct {
	Content           []Part
	StructuredContent json.RawMessage
	IsError           bool
}

// RawValue is a final value passed on as data. A nested kernel returns it, in
// place of rendered parts, to a caller that asked with WithRawValue.
type RawValue struct{ Value any }

type rawValueKey struct{}

// WithRawValue asks the kernel evaluated under ctx for its final value itself.
// Text written for a model cannot be turned back into it: [] and "[]" look the
// same. An evaluation that printed output still returns parts; image shapes
// in the value ride along raw, and the caller records them as media.
func WithRawValue(ctx context.Context) context.Context {
	return context.WithValue(ctx, rawValueKey{}, true)
}

// WantsRawValue reports whether ctx came from WithRawValue.
func WantsRawValue(ctx context.Context) bool {
	want, _ := ctx.Value(rawValueKey{}).(bool)
	return want
}

// Method is one callable installed under the runtime's root object. Name may
// contain dots ("sessions.read") to build nested objects.
type Method struct {
	Name string
	Call func(ctx context.Context, args map[string]any) (*Result, error)
}

// OnlyArgs refuses arguments a method does not take. Silently ignoring an
// unknown key hides typos ({projectId: ...}); naming the accepted keys turns
// the mistake into a one-shot fix.
func OnlyArgs(args map[string]any, allowed ...string) error {
	for key := range args {
		known := false
		for _, name := range allowed {
			if key == name {
				known = true
				break
			}
		}
		if !known {
			suggestion := ClosestName(key, allowed)
			if suggestion != "" {
				return Errorf("unknown argument %q; did you mean %q? this method takes: %s", key, suggestion, strings.Join(allowed, ", "))
			}
			return Errorf("unknown argument %q; this method takes: %s", key, strings.Join(allowed, ", "))
		}
	}
	return nil
}

// ClosestName finds the accepted name nearest to a misspelled one. The
// threshold is deliberately tight: a wrong hint is worse than no hint.
func ClosestName(got string, allowed []string) string {
	best, bestDistance := "", 3
	for _, name := range allowed {
		d := editDistance(strings.ToLower(got), strings.ToLower(name))
		if d < bestDistance {
			best, bestDistance = name, d
		}
	}
	return best
}

func editDistance(a, b string) int {
	prev := make([]int, len(b)+1)
	for j := range prev {
		prev[j] = j
	}
	for i := 1; i <= len(a); i++ {
		cur := make([]int, len(b)+1)
		cur[0] = i
		for j := 1; j <= len(b); j++ {
			cost := 1
			if a[i-1] == b[j-1] {
				cost = 0
			}
			cur[j] = min(cur[j-1]+1, prev[j]+1, prev[j-1]+cost)
		}
		prev = cur
	}
	return prev[len(b)]
}

// Options configures one runtime's limits and wording. Zero values select the
// defaults below, so a caller only sets what it needs to change.
type Options struct {
	// Root is the object scripts call, such as "cua" or "console".
	Root string
	// Timeout is the default budget for one evaluation.
	Timeout time.Duration
	// MaxCodeBytes caps the source text accepted in one call.
	MaxCodeBytes int
	// MaxResultText caps the text pulled out of one evaluation.
	MaxResultText int
	// MaxImages caps inline images carried by one completion.
	MaxImages int
	// InterruptMessage is reported when an evaluation is interrupted. Callers
	// whose actions may already have taken effect should say so here.
	InterruptMessage string
	// PlainResults makes root.* methods return their structured data directly
	// instead of the {content, structuredContent, isError} wrapper. A method
	// that returned only text or images still gets the wrapper, so nothing is
	// lost. Off by default: computer use relies on the wrapper for images.
	PlainResults bool
	// MemoryLimit caps JavaScript heap allocation in bytes. Default is 128 MiB (DefaultMemoryLimit). Negative value means unbounded.
	MemoryLimit int64
	// Redact, when set, cleans the text pulled out of one evaluation before it
	// is cut or spilled.
	Redact func(text string) string
	// Spill saves text over MaxResultText and returns its path, so the cut
	// part can still be read. Nil drops it.
	Spill func(text string) (path string, err error)
	// RawStrings renders a string result as plain text instead of JSON.
	RawStrings bool
	// TrackAwaits compiles scripts so that the globals __awaited, __resumed,
	// __eachOf and __carried, which the caller installs, see every await and
	// promise callback. Untracked runs when a script holds one they will not see.
	TrackAwaits bool
	Untracked   func()
	// OnEval runs as an evaluation begins, once those before it have ended.
	OnEval func()
}

// Defaults applied by New.
const (
	DefaultTimeout       = 5 * time.Minute
	DefaultMaxCodeBytes  = 200_000
	DefaultMaxResultText = 100_000
	DefaultMaxImages     = 4
	DefaultMemoryLimit   = 128 * 1024 * 1024 // 128 MiB
)

func (o Options) withDefaults() Options {
	if o.Root == "" {
		o.Root = "kernel"
	}
	if o.Timeout <= 0 {
		o.Timeout = DefaultTimeout
	}
	if o.MaxCodeBytes <= 0 {
		o.MaxCodeBytes = DefaultMaxCodeBytes
	}
	if o.MaxResultText <= 0 {
		o.MaxResultText = DefaultMaxResultText
	}
	if o.MaxImages <= 0 {
		o.MaxImages = DefaultMaxImages
	}
	if o.InterruptMessage == "" {
		o.InterruptMessage = "execution stopped; completion is unknown. Inspect fresh state before retrying."
	}
	if o.MemoryLimit == 0 {
		o.MemoryLimit = DefaultMemoryLimit
	} else if o.MemoryLimit < 0 {
		o.MemoryLimit = 0 // unbounded
	}
	return o
}

// Runtime is one persistent JavaScript interpreter with a preinstalled root
// object. Runtimes are guarded by mu for serialized evaluation.
type Runtime struct {
	mu     sync.Mutex
	rt     *moejs.Runtime
	loop   *eventloop.Loop
	opts   Options
	method map[string]Method
	output []string
	// produced counts image parts handed to script code this evaluation, so a
	// screenshot the script never returned can be reported.
	produced atomic.Int64
	// surfaced collects every image a method returned this evaluation, so one the
	// script never returned is still shown to the model.
	surfaced []map[string]any
	evalCtx  context.Context
	cancel   func() bool
}

// New builds a runtime and installs print plus the root object from methods.
func New(opts Options, methods []Method) (*Runtime, error) {
	opts = opts.withDefaults()
	moeOpts := moejs.Options{}
	if opts.MemoryLimit > 0 {
		moeOpts.MemoryLimit = opts.MemoryLimit
	}
	rt := moejs.NewRuntime(moeOpts)
	loop, err := eventloop.New(rt, eventloop.Options{})
	if err != nil {
		return nil, err
	}
	r := &Runtime{
		rt:     rt,
		loop:   loop,
		opts:   opts,
		method: make(map[string]Method, len(methods)),
	}

	if err := r.rt.SetGlobal("print", moejs.NativeFunc(r.print)); err != nil {
		return nil, err
	}

	rootMap := make(map[string]any)
	for _, method := range methods {
		if strings.TrimSpace(method.Name) == "" || method.Call == nil {
			continue
		}
		name := method.Name
		r.method[name] = method

		parts := strings.Split(name, ".")
		cur := rootMap
		for _, part := range parts[:len(parts)-1] {
			if part == "" {
				return nil, fmt.Errorf("empty path segment in %q", name)
			}
			next, ok := cur[part].(map[string]any)
			if !ok {
				next = make(map[string]any)
				cur[part] = next
			}
			cur = next
		}
		leaf := parts[len(parts)-1]
		cur[leaf] = moejs.NativeFunc(func(realm *moejs.Realm, this moejs.Value, args []moejs.Value) (moejs.Value, error) {
			return r.callMethod(name, realm, args)
		})
	}

	if err := r.rt.SetGlobal(opts.Root, rootMap); err != nil {
		return nil, err
	}

	if opts.Root != "console" {
		_ = r.rt.SetGlobal("console", map[string]any{
			"log": moejs.NativeFunc(r.print),
		})
	}

	if err := r.guardUnknownMembers(opts.Root); err != nil {
		return nil, err
	}

	return r, nil
}

// SetCancel installs the hook polled while a method call is in flight.
func (r *Runtime) SetCancel(fn func() bool) {
	r.cancel = fn
}

// SetGlobal installs a named value on the global object.
func (r *Runtime) SetGlobal(name string, val any) error {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.rt.SetGlobal(name, val)
}

// RunInitScript compiles and executes a script against the runtime without
// the evaluation wrappers or result rendering.
func (r *Runtime) RunInitScript(code string) error {
	r.mu.Lock()
	defer r.mu.Unlock()
	s, err := moejs.CompileScript("init.js", code)
	if err != nil {
		return err
	}
	_, err = r.rt.RunScript(s)
	return err
}

// print collects text output. The completion value is reported separately, so
// print is for narration and intermediate values, mirroring a REPL.
func (r *Runtime) print(realm *moejs.Realm, this moejs.Value, args []moejs.Value) (moejs.Value, error) {
	parts := make([]string, 0, len(args))
	for _, arg := range args {
		// Scalar fast path: print mostly narrates strings and numbers,
		// which need no ToGo walk. Rendering matches the ToGo path below.
		switch arg.Type() {
		case moejsEngine.TypeString:
			parts = append(parts, arg.AsString().GoString())
			continue
		case moejsEngine.TypeNull:
			parts = append(parts, "null")
			continue
		case moejsEngine.TypeNumber, moejsEngine.TypeBoolean:
			if raw, err := r.rt.AppendJSON(nil, arg); err == nil {
				parts = append(parts, string(raw))
				continue
			}
		}
		val, err := r.rt.ToGo(arg)
		if err != nil {
			parts = append(parts, fmt.Sprint(arg))
			continue
		}
		if s, ok := val.(string); ok {
			parts = append(parts, s)
		} else if val == nil {
			parts = append(parts, "null")
		} else {
			raw, err := json.Marshal(val)
			if err == nil {
				parts = append(parts, string(raw))
			} else {
				parts = append(parts, fmt.Sprint(val))
			}
		}
	}
	r.output = append(r.output, strings.Join(parts, " "))
	return moejs.Undefined(), nil
}

// callMethod is every root.* method: one object argument in, one result
// object out. Method failures throw as JavaScript errors so the model sees the
// caller's own message and can react, rather than getting a harness abort.
func (r *Runtime) callMethod(name string, realm *moejs.Realm, args []moejs.Value) (moejs.Value, error) {
	argsMap := map[string]any{}
	if len(args) > 0 && !args[0].IsUndefined() && !args[0].IsNull() {
		exported, err := r.rt.ToGo(args[0])
		if err != nil {
			return moejs.Undefined(), fmt.Errorf("%s.%s: %w", r.opts.Root, name, err)
		}
		m, ok := exported.(map[string]any)
		if !ok {
			return moejs.Undefined(), fmt.Errorf("%s.%s takes a single object argument", r.opts.Root, name)
		}
		argsMap = pruneNulls(m)
	}
	ctx := r.evalCtx
	if ctx == nil {
		ctx = context.Background()
	}
	method, ok := r.method[name]
	if !ok {
		return moejs.Undefined(), fmt.Errorf("%s.%s is not installed", r.opts.Root, name)
	}
	result, err := method.Call(ctx, argsMap)
	if err != nil {
		return moejs.Undefined(), err
	}
	return r.resultObject(result)
}

// pruneNulls drops null-valued keys.
func pruneNulls(args map[string]any) map[string]any {
	out := make(map[string]any, len(args))
	for key, value := range args {
		if value == nil {
			continue
		}
		out[key] = value
	}
	return out
}

// resultObject renders a method result for script code: text and image parts
// plus the typed structured view the next call's arguments come from.
func (r *Runtime) resultObject(result *Result) (moejs.Value, error) {
	if result == nil {
		result = &Result{}
	}
	if r.opts.PlainResults && !result.IsError && len(result.Content) == 0 && len(result.StructuredContent) > 0 {
		var decoded any
		if json.Unmarshal(result.StructuredContent, &decoded) == nil {
			return r.rt.FromGo(decoded)
		}
	}
	content := make([]any, 0, len(result.Content))
	for _, part := range result.Content {
		switch part.Type {
		case "text":
			content = append(content, map[string]any{"type": "text", "text": part.Text})
		case "image":
			r.produced.Add(1)
			img := map[string]any{
				"type": "image", "data": base64.StdEncoding.EncodeToString(part.Data), "mimeType": part.MIMEType,
			}
			r.surfaced = append(r.surfaced, img)
			content = append(content, img)
		}
	}
	var structured any = map[string]any{}
	if len(result.StructuredContent) > 0 {
		var decoded any
		if json.Unmarshal(result.StructuredContent, &decoded) == nil && decoded != nil {
			structured = decoded
		}
	}
	return r.rt.FromGo(map[string]any{
		"content":           content,
		"structuredContent": structured,
		"isError":           result.IsError,
	})
}

var topLevelDeclRegex = regexp.MustCompile(`(?m)^\s*(?:(?:var|let|const)\s+([a-zA-Z_$][a-zA-Z0-9_$]*)\s*=|(?:\basync\s+)?\bfunction(?:\s*\*)?\s+([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\()`)

var destructuredDeclRegex = regexp.MustCompile(`(?m)^\s*(?:var|let|const)\s+[{\[]([^}\]=]*)[}\]]\s*=`)

var identRegex = regexp.MustCompile(`^[a-zA-Z_$][a-zA-Z0-9_$]*$`)

func globalExportEpilogue(code string) string {
	masked := maskNonCode(code)
	matches := topLevelDeclRegex.FindAllStringSubmatch(masked, -1)
	var exports []string
	seen := make(map[string]bool)
	for _, m := range destructuredDeclRegex.FindAllStringSubmatch(masked, -1) {
		for _, part := range strings.Split(m[1], ",") {
			if i := strings.LastIndex(part, ":"); i >= 0 {
				part = part[i+1:]
			}
			name := strings.TrimSpace(strings.TrimPrefix(strings.TrimSpace(part), "..."))
			if identRegex.MatchString(name) && !seen[name] {
				seen[name] = true
				exports = append(exports, fmt.Sprintf("try { globalThis.%s = %s; } catch (_) {}", name, name))
			}
		}
	}
	for _, m := range matches {
		name := m[1]
		if name == "" {
			name = m[2]
		}
		if name != "" && !seen[name] {
			seen[name] = true
			exports = append(exports, fmt.Sprintf("try { globalThis.%s = %s; } catch (_) {}", name, name))
		}
	}
	if len(exports) == 0 {
		return ""
	}
	return "\n" + strings.Join(exports, "\n") + "\n"
}

// maskNonCode blanks string, template, regex and comment contents
// (newlines kept, byte length preserved) so declaration regexes cannot
// match inside literals: replacement content mentioning const at column
// 0 must not be rewritten to var.
func maskNonCode(code string) string { return maskCode(code, ' ') }

// maskCode is maskNonCode with a chosen fill for literals. Comments are always
// blanked, so a visible fill tells a literal apart from empty space.
func maskCode(code string, literal byte) string {
	out := []byte(code)
	fill := func(i int, c byte) {
		if out[i] != 10 && out[i] != 13 {
			out[i] = c
		}
	}
	mask := func(i int) { fill(i, literal) }
	blank := func(i int) { fill(i, ' ') }
	type frame struct {
		template bool
		sub      bool
		braces   int
	}
	stack := []frame{{}}
	var quote byte
	regexMode, inClass, lineComment, blockComment := false, false, false, false
	lastChar := byte(0)
	lastWord := ""
	isKeyword := func(w string) bool {
		switch w {
		case "return", "typeof", "case", "delete", "void", "in", "of", "instanceof", "new", "await", "yield", "do", "else":
			return true
		}
		return false
	}
	isIdent := func(c byte) bool {
		return c == '_' || c == '$' || c >= '0' && c <= '9' || c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= 128
	}
	regexOK := func() bool {
		if lastWord != "" {
			return isKeyword(lastWord)
		}
		switch lastChar {
		case 0, '(', '[', '{', ',', ';', ':', '?', '!', '&', '|', '+', '-', '*', '%', '^', '~', '=', '<', '>':
			return true
		}
		return false
	}
	valueEnd := func() { lastChar = 34; lastWord = "" }
	for i := 0; i < len(code); i++ {
		c := code[i]
		top := &stack[len(stack)-1]
		if top.template {
			switch {
			case c == 92:
				mask(i)
				if i+1 < len(code) {
					mask(i + 1)
					i++
				}
			case c == 96:
				mask(i)
				stack = stack[:len(stack)-1]
				valueEnd()
			case c == '$' && i+1 < len(code) && code[i+1] == '{':
				mask(i)
				mask(i + 1)
				i++
				stack = append(stack, frame{sub: true})
			default:
				mask(i)
			}
			continue
		}
		if quote != 0 {
			switch {
			case c == 92:
				mask(i)
				if i+1 < len(code) {
					mask(i + 1)
					i++
				}
			case c == quote:
				mask(i)
				quote = 0
				valueEnd()
			case c == 10:
				quote = 0
			default:
				mask(i)
			}
			continue
		}
		if lineComment {
			if c == 10 {
				lineComment = false
			} else {
				blank(i)
			}
			continue
		}
		if blockComment {
			blank(i)
			if c == '*' && i+1 < len(code) && code[i+1] == '/' {
				blank(i + 1)
				i++
				blockComment = false
			}
			continue
		}
		if regexMode {
			switch {
			case c == 92:
				mask(i)
				if i+1 < len(code) {
					mask(i + 1)
					i++
				}
			case c == 10:
				regexMode = false
				valueEnd()
			case c == '[':
				inClass = true
				mask(i)
			case c == ']':
				inClass = false
				mask(i)
			case c == '/' && !inClass:
				mask(i)
				regexMode = false
				for i+1 < len(code) && (code[i+1] >= 'a' && code[i+1] <= 'z' || code[i+1] >= 'A' && code[i+1] <= 'Z') {
					i++
					mask(i)
				}
				valueEnd()
			default:
				mask(i)
			}
			continue
		}
		switch {
		case c == 39 || c == 34:
			quote = c
			mask(i)
			lastWord = ""
		case c == 96:
			mask(i)
			stack = append(stack, frame{template: true})
			lastWord = ""
		case c == '/' && i+1 < len(code) && code[i+1] == '/':
			blank(i)
			blank(i + 1)
			i++
			lineComment = true
		case c == '/' && i+1 < len(code) && code[i+1] == '*':
			blank(i)
			blank(i + 1)
			i++
			blockComment = true
		case c == '/' && regexOK():
			mask(i)
			regexMode = true
			inClass = false
			lastWord = ""
		case c == '{':
			top.braces++
			lastChar = c
			lastWord = ""
		case c == '}':
			if top.sub && top.braces == 0 {
				mask(i)
				stack = stack[:len(stack)-1]
			} else {
				top.braces--
				lastChar = c
				lastWord = ""
			}
		case isIdent(c):
			lastWord += string([]byte{c})
			lastChar = c
		case c == ' ' || c == 9 || c == 10 || c == 13:
		default:
			lastChar = c
			lastWord = ""
		}
	}
	return string(out)
}

// replDeclRegex matches column-0 const/let declarations. In a REPL each
// evaluation shares one global scope, so `const content = ...` on two turns
// would throw "Identifier has already been declared"; var rebinds instead.
var replDeclRegex = regexp.MustCompile(`(?m)^(const|let)\s+`)

func relaxTopLevelDecls(code string) string {
	masked := maskNonCode(code)
	locs := replDeclRegex.FindAllStringSubmatchIndex(masked, -1)
	if len(locs) == 0 {
		return code
	}
	var b strings.Builder
	b.Grow(len(code))
	last := 0
	for _, loc := range locs {
		b.WriteString(code[last:loc[0]])
		b.WriteString("var ")
		last = loc[1]
	}
	b.WriteString(code[last:])
	return b.String()
}

// followedRegex matches scripts that trackAwaits has something to do in.
var followedRegex = regexp.MustCompile(`await|then|catch|finally`)

func (r *Runtime) compile(code string) (*moejs.Script, error) {
	if !r.opts.TrackAwaits || !followedRegex.MatchString(code) {
		return wrapTopLevelAwait(code)
	}
	tracked, complete := trackAwaits(code)
	s, err := wrapTopLevelAwait(tracked)
	if err != nil {
		// The error to report is the one in the script as it was written.
		complete = false
		s, err = wrapTopLevelAwait(code)
	}
	if err == nil && !complete && r.opts.Untracked != nil {
		r.opts.Untracked()
	}
	return s, err
}

// wrapTopLevelAwait compiles code directly as a script, or wraps top-level
// await in an async IIFE if top-level await is encountered.
func wrapTopLevelAwait(code string) (*moejs.Script, error) {
	s, err := moejs.CompileScript("eval.js", relaxTopLevelDecls(code))
	if err == nil {
		return s, nil
	}
	if !strings.Contains(code, "await") {
		return nil, err
	}
	// The wrappers add no line before the script's first one, so the line
	// numbers in errors stay the script's own.
	body := strings.TrimRight(code, " \t\r\n")
	if sExpr, errExpr := moejs.CompileScript("eval.js", "(async () => ("+body+"\n))()"); errExpr == nil {
		return sExpr, nil
	}
	body = relaxTopLevelDecls(body)
	epilogue := globalExportEpilogue(body)
	if sTail := compileTail(body, epilogue); sTail != nil {
		return sTail, nil
	}
	// This error is the one to report: the first compile only ever complains
	// that await is not allowed at the top level.
	return moejs.CompileScript("eval.js", wrapAsync(body+"\n", epilogue))
}

func wrapAsync(body, epilogue string) string {
	return "(async () => { try { " + body + "} finally {" + epilogue + "}\n})()"
}

// statementRegex matches a statement that has no value to return.
var statementRegex = regexp.MustCompile(`^(?:const|let|var|if|else|for|while|do|switch|try|catch|finally|with|return|throw|break|continue|import|export|class|(?:async\s+)?function)\b`)

// loopHeadRegex matches the keyword before a loop's parentheses.
var loopHeadRegex = regexp.MustCompile(`\b(?:for|for\s+await|while)\s*$`)

// compileTail makes the script return its final expression, however many lines
// that spans. It tries each top-level statement start from the end until
// `return (tail)` compiles, and gives up at a statement that has no value.
func compileTail(code, epilogue string) *moejs.Script {
	masked := maskCode(code, 'x')
	end := len(strings.TrimRight(masked, "; \t\r\n"))
	depth := 0
	for at := end - 1; at >= 0; at-- {
		switch masked[at] {
		case ')', ']', '}':
			depth++
		case '(', '[', '{':
			depth--
		case ' ', '\t', '\r', '\n', ';':
			continue
		}
		head := strings.TrimRight(masked[:at], " \t")
		if depth != 0 || head != "" && strings.IndexByte("\n;}", head[len(head)-1]) < 0 {
			continue
		}
		if continuesStatement(head, code[at]) {
			continue
		}
		if statementRegex.MatchString(masked[at:end]) {
			return nil
		}
		wrapped := wrapAsync(code[:at]+"return ("+code[at:end]+"\n);\n", epilogue)
		if s, err := moejs.CompileScript("eval.js", wrapped); err == nil {
			return s
		}
	}
	return nil
}

// continuesStatement reports whether a line starting with first belongs to the
// statement before it: JavaScript joins such lines, and the body of a loop must
// not become the script's return value.
func continuesStatement(head string, first byte) bool {
	trimmed := strings.TrimRight(head, " \t\r\n")
	if trimmed == "" {
		return false
	}
	last := trimmed[len(trimmed)-1]
	if strings.IndexByte("([`+-/", first) >= 0 {
		// After a block's own line an operator starts a new statement; on the
		// same line as the brace it uses the value before it.
		sameLine := !strings.HasSuffix(strings.TrimRight(head, " \t"), "\n")
		if last != ';' && (last != '}' || sameLine) {
			return true
		}
	}
	if last != ')' {
		return false
	}
	depth := 0
	for i := len(trimmed) - 1; i >= 0; i-- {
		switch trimmed[i] {
		case ')':
			depth++
		case '(':
			depth--
			if depth == 0 {
				return loopHeadRegex.MatchString(trimmed[:i])
			}
		}
	}
	return false
}

// Eval runs code and converts the outcome to harness content parts. The
// returned error is nil on success; a *Error carries a model-visible failure
// (bad code, method refusal), anything else aborts the turn.
func (r *Runtime) Eval(ctx context.Context, code string, timeout time.Duration) (any, error) {
	if strings.TrimSpace(code) == "" {
		return nil, Errorf("no code to run")
	}
	if len(code) > r.opts.MaxCodeBytes {
		return nil, Errorf("code is %d bytes, over the %d limit", len(code), r.opts.MaxCodeBytes)
	}
	if ctx.Err() != nil {
		return nil, Errorf("execution cancelled before it started")
	}
	if timeout <= 0 {
		timeout = r.opts.Timeout
	}

	r.mu.Lock()
	defer r.mu.Unlock()

	callCtx := newEvalClock(ctx, timeout)
	defer callCtx.stop()

	r.output = nil
	r.produced.Store(0)
	r.surfaced = nil
	r.evalCtx = callCtx
	defer func() { r.evalCtx = nil }()

	if r.opts.OnEval != nil {
		r.opts.OnEval()
	}

	s, compileErr := r.compile(code)
	if compileErr != nil {
		return nil, Errorf("JavaScript error: %s\n%s", jsErrorText(compileErr), compileHint(code, compileErr))
	}

	r.rt.ClearInterrupt()

	stop := context.AfterFunc(callCtx, func() {
		r.loop.Interrupt(context.Cause(callCtx))
	})
	defer stop()

	var completion moejs.Value = moejs.Undefined()
	var completionErr error
	var panicked any

	runErr := func() (rErr error) {
		defer func() {
			if p := recover(); p != nil {
				panicked = p
			}
		}()
		return r.loop.Run(func(rt *moejs.Runtime) error {
			val, err := rt.RunScript(s)
			if err != nil {
				return err
			}
			if _, _, ok := moejs.PromiseResult(val); ok {
				holdDone := r.loop.Hold()
				then, err := rt.Get(val, "then")
				if err != nil {
					holdDone(nil)
					return err
				}
				onResolve := rt.Function("onResolve", 1, func(realm *moejs.Realm, this moejs.Value, args []moejs.Value) (moejs.Value, error) {
					completion = moejs.Arg(args, 0)
					holdDone(nil)
					return moejs.Undefined(), nil
				})
				onReject := rt.Function("onReject", 1, func(realm *moejs.Realm, this moejs.Value, args []moejs.Value) (moejs.Value, error) {
					arg := moejs.Arg(args, 0)
					if stack, err := rt.Get(arg, "stack"); err == nil && !stack.IsUndefined() {
						if s, err := rt.ToGo(stack); err == nil && s != nil && s != "" {
							completionErr = fmt.Errorf("%v", s)
						}
					}
					if completionErr == nil {
						if msg, err := rt.Get(arg, "message"); err == nil && !msg.IsUndefined() {
							name, _ := rt.Get(arg, "name")
							nameStr, _ := rt.ToGo(name)
							msgStr, _ := rt.ToGo(msg)
							if nameStr != nil && nameStr != "" {
								completionErr = fmt.Errorf("%v: %v", nameStr, msgStr)
							} else {
								completionErr = fmt.Errorf("%v", msgStr)
							}
						} else if exc, ok := r.rt.ToGo(arg); ok == nil && exc != nil {
							completionErr = fmt.Errorf("%v", exc)
						} else {
							completionErr = errors.New("promise rejected")
						}
					}
					holdDone(nil)
					return moejs.Undefined(), nil
				})
				_, err = rt.CallFunction(then, val, onResolve, onReject)
				return err
			}
			completion = val
			return nil
		})
	}()

	if panicked != nil {
		if err, ok := panicked.(error); ok && errors.Is(err, moejs.ErrMemoryLimit) {
			r.rt.ClearInterrupt()
			return nil, r.failure("JavaScript memory limit exceeded (%d MB limit); inspect fresh state before retrying", r.opts.MemoryLimit/(1024*1024))
		}
		if isInterruptErr(panicked) {
			r.rt.ClearInterrupt()
			return nil, r.failure("%s", r.opts.InterruptMessage)
		}
		panic(panicked)
	}

	if errors.Is(runErr, moejs.ErrMemoryLimit) {
		r.rt.ClearInterrupt()
		return nil, r.failure("JavaScript memory limit exceeded (%d MB limit); inspect fresh state before retrying", r.opts.MemoryLimit/(1024*1024))
	}

	if isInterrupt(runErr) {
		r.rt.ClearInterrupt()
		return nil, r.failure("%s", r.opts.InterruptMessage)
	}
	if runErr != nil {
		return nil, r.failure("JavaScript error: %s", jsErrorText(runErr))
	}
	if completionErr != nil {
		return nil, r.failure("JavaScript error: %s", jsErrorText(completionErr))
	}
	if raw, _ := ctx.Value(rawValueKey{}).(bool); raw && len(r.output) == 0 {
		if value, err := r.rt.ToGo(completion); err == nil && value != nil {
			return RawValue{Value: value}, nil
		}
	}
	return r.renderCompletion(completion)
}

// compileHint says what a parse failure means for the model: the script never
// started, so none of its declarations or edits exist.
func compileHint(code string, err error) string {
	hint := "[Nothing in this script ran: no variables were defined and no file was changed. Fix the syntax and send the whole script again.]"
	if strings.Contains(code, "`") && strings.Contains(code, "${") {
		hint += "\n[A `${...}` inside a backtick string is JavaScript interpolation, so Kotlin/shell/JS-template text pasted into one breaks. Write it as \\${...}, or build the text from single-quoted lines joined with \"\\n\".]"
	}
	return hint
}

// failure builds an evaluation error that keeps what the script had printed.
func (r *Runtime) failure(format string, args ...any) *Error {
	err := Errorf(format, args...)
	err.Output = r.capText(strings.Join(r.output, "\n"))
	if n := len(r.surfaced); n > 0 {
		err.Msg += fmt.Sprintf("\n[%d image(s) captured before the failure are not shown]", n)
	}
	return err
}

func isInterrupt(err error) bool {
	if err == nil {
		return false
	}
	var ie *moejs.InterruptedError
	return errors.As(err, &ie)
}

func isInterruptErr(v any) bool {
	if v == nil {
		return false
	}
	if err, ok := v.(error); ok {
		var ie *moejs.InterruptedError
		return errors.As(err, &ie)
	}
	return false
}

func jsErrorText(err error) string {
	if err == nil {
		return ""
	}
	const head, tail = 1000, 3000
	text := err.Error()
	if len(text) > head+tail {
		// The end matters as much as the start: a failed command prints its
		// error last.
		text = strings.ToValidUTF8(text[:head], "") + "\n… [truncated] …\n" + strings.ToValidUTF8(text[len(text)-tail:], "")
	}
	return text
}

// renderCompletion converts print output plus the completion value to harness
// parts. Image-shaped objects anywhere in the completion become native image
// parts; everything else becomes text.
func (r *Runtime) renderCompletion(completion moejs.Value) ([]map[string]any, error) {
	var texts []string
	texts = append(texts, r.output...)
	images, notes, err := r.collectImages(completion)
	if err != nil {
		return nil, err
	}
	texts = append(texts, notes...)
	images = r.appendUnreturned(images)
	if !completion.IsUndefined() {
		if rendered := r.stringifyCompletion(completion); rendered != "" {
			texts = append(texts, rendered)
		}
	}
	joined := strings.Join(texts, "\n")
	if strings.TrimSpace(joined) == "" && len(images) == 0 {
		joined = "(no output)"
	}
	out := []map[string]any{{"type": "text", "text": r.capText(joined)}}
	return append(out, images...), nil
}

// capText bounds the text pulled out of one evaluation.
func (r *Runtime) capText(text string) string {
	if r.opts.Redact != nil {
		text = r.opts.Redact(text)
	}
	if len(text) <= r.opts.MaxResultText {
		return text
	}
	if r.opts.Spill != nil {
		if path, err := r.opts.Spill(text); err == nil {
			head := r.opts.MaxResultText * 7 / 10
			tail := r.opts.MaxResultText - head
			return strings.ToValidUTF8(text[:head], "") +
				fmt.Sprintf("\n\n[... %d characters left out here; the full result is saved to %s ...]\n\n", len(text)-head-tail, path) +
				strings.ToValidUTF8(text[len(text)-tail:], "")
		}
	}
	cut := len(text) - r.opts.MaxResultText
	return text[:r.opts.MaxResultText] + fmt.Sprintf("\n… [truncated: %d more characters; request less, for example with a limit argument, or print only the fields you need]", cut)
}

// stringifyCompletion renders the completion value as JSON, which is how the
// model reads structured observations back.
func (r *Runtime) stringifyCompletion(completion moejs.Value) string {
	// Fast path: scalars render without a ToGo walk of the value graph.
	// Strings honor RawStrings; numbers/bools/null go through AppendJSON.
	// Objects/arrays keep the ToGo path so stripImageData still blanks
	// base64 image payloads already extracted as parts.
	switch completion.Type() {
	case moejsEngine.TypeString:
		text := completion.AsString().GoString()
		if r.opts.RawStrings {
			return text
		}
		raw, err := json.Marshal(text)
		if err != nil {
			return fmt.Sprintf("[result not shown: could not encode the final value as JSON: %v]", err)
		}
		return string(raw)
	case moejsEngine.TypeNumber, moejsEngine.TypeBoolean, moejsEngine.TypeNull:
		raw, err := r.rt.AppendJSON(nil, completion)
		if err != nil {
			return fmt.Sprintf("[result not shown: could not encode the final value as JSON: %v]", err)
		}
		text := string(raw)
		if text == "null" {
			return ""
		}
		return text
	}
	exported, err := r.rt.ToGo(completion)
	if err != nil {
		return fmt.Sprintf("[result not shown: could not convert the final value: %v]", err)
	}
	if exported == nil {
		return ""
	}
	if text, ok := exported.(string); ok && r.opts.RawStrings {
		return text
	}
	exported = stripImageData(exported)
	raw, err := json.Marshal(exported)
	if err != nil {
		return fmt.Sprintf("[result not shown: could not encode the final value as JSON: %v]", err)
	}
	text := string(raw)
	if text == "null" || text == "{}" {
		return ""
	}
	return text
}

// stripImageData removes base64 payloads from image-shaped objects before the
// completion is rendered as text. The image itself is returned as a provider
// image part; keeping its data in the text would double the token cost.
func stripImageData(value any) any {
	switch v := value.(type) {
	case map[string]any:
		if kind, _ := v["type"].(string); kind == "image" {
			if _, ok := v["data"].(string); ok {
				out := make(map[string]any, len(v))
				for key, item := range v {
					if key == "data" {
						out[key] = "[image data omitted]"
					} else {
						out[key] = item
					}
				}
				return out
			}
		}
		out := make(map[string]any, len(v))
		for key, item := range v {
			out[key] = stripImageData(item)
		}
		return out
	case []any:
		out := make([]any, len(v))
		for i, item := range v {
			out[i] = stripImageData(item)
		}
		return out
	case []map[string]any:
		out := make([]any, len(v))
		for i, item := range v {
			out[i] = stripImageData(item)
		}
		return out
	default:
		return value
	}
}

// collectImages walks the completion value for image-shaped objects and
// converts them to harness parts. Data must be valid base64: a hand-built image
// object with garbage data fails loudly rather than reaching the provider as a
// corrupt block.
func (r *Runtime) collectImages(completion moejs.Value) ([]map[string]any, []string, error) {
	if completion.IsUndefined() {
		return nil, nil, nil
	}
	exported, err := r.rt.ToGo(completion)
	if err != nil || exported == nil {
		return nil, nil, nil
	}
	found := findImageShapes(exported)
	var out []map[string]any
	var notes []string
	for i, shape := range found {
		if i >= r.opts.MaxImages {
			notes = append(notes, fmt.Sprintf("[%d more image(s) omitted]", len(found)-r.opts.MaxImages))
			break
		}
		if _, err := base64.StdEncoding.DecodeString(shape.data); err != nil {
			return nil, nil, Errorf("image data is not valid base64")
		}
		mimeType := shape.mimeType
		if mimeType == "" {
			mimeType = "image/png"
		}
		out = append(out, map[string]any{"type": "image", "data": shape.data, "mimeType": mimeType})
	}
	return out, notes, nil
}

type imageShape struct {
	data     string
	mimeType string
}

// findImageShapes collects every {type:'image', data} object in the value,
// descending into arrays and objects. Only exact type matches count: a text
// field that happens to mention images is left alone.
func findImageShapes(value any) []imageShape {
	var out []imageShape
	var walk func(node any)
	walk = func(node any) {
		switch v := node.(type) {
		case map[string]any:
			if kind, _ := v["type"].(string); kind == "image" {
				if data, _ := v["data"].(string); data != "" {
					mimeType, _ := v["mimeType"].(string)
					out = append(out, imageShape{data: data, mimeType: mimeType})
					return
				}
			}
			for _, item := range v {
				walk(item)
			}
		case []any:
			for _, item := range v {
				walk(item)
			}
		case []map[string]any:
			for _, item := range v {
				walk(item)
			}
		}
	}
	walk(value)
	return out
}

// ImagePartsToContentParts extracts the image parts a raw value carries, in
// the harness part shape media-merging callers expect. A caller that hands a
// nested kernel raw result back to a script records these as that call's media,
// so an image in the value still reaches the model even though the script got
// the value itself. At most max parts are returned; max <= 0 means no cap.
// Shapes whose data is not valid base64 are skipped, never sent corrupt.
func ImagePartsToContentParts(value any, max int) []map[string]any {
	var out []map[string]any
	for _, shape := range findImageShapes(value) {
		if max > 0 && len(out) >= max {
			break
		}
		if _, err := base64.StdEncoding.DecodeString(shape.data); err != nil {
			continue
		}
		mimeType := shape.mimeType
		if mimeType == "" {
			mimeType = "image/png"
		}
		out = append(out, map[string]any{"type": "image", "data": shape.data, "mimeType": mimeType})
	}
	return out
}

// appendUnreturned adds images a method produced that the completion did not
// return, so a screenshot kept in a variable still reaches the model. Matching
// is by data, so an image the completion already returned is not sent twice.
func (r *Runtime) appendUnreturned(images []map[string]any) []map[string]any {
	seen := make(map[string]bool, len(images))
	for _, img := range images {
		if data, ok := img["data"].(string); ok {
			seen[data] = true
		}
	}
	for _, img := range r.surfaced {
		data, _ := img["data"].(string)
		if seen[data] || len(images) >= r.opts.MaxImages {
			continue
		}
		seen[data] = true
		images = append(images, img)
	}
	return images
}
