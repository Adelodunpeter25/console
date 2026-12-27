// CGo bindings to the Cua Driver C ABI (trycua/cua, libs/cua-driver, MIT).
// The shared library is loaded at runtime from CUA_DRIVER_LIB_PATH or
// next to the server binary — the build does not need the library, and callers
// fall back when it is absent.
//
// Only the host/protocol boundary lives here. Cua implements every tool.
package cua

/*
#cgo linux LDFLAGS: -ldl
#ifdef _WIN32
#include <windows.h>
#else
#include <dlfcn.h>
#endif
#include <stdlib.h>
#include <stdint.h>
#include <stdbool.h>

// ABI 1.1 (cua_driver_abi.h). Kept as C mirrors of the header's types so the
// struct layouts match the Rust #[repr(C)] exports exactly.
#define CUA_ABI_MAJOR 1
#define CUA_ABI_MINOR 1

typedef int32_t CuaDriverStatus;

typedef struct {
	uint8_t *data;
	size_t len;
	size_t capacity;
} CuaDriverBuffer;

typedef struct {
	uint32_t struct_size;
	uint16_t major;
	uint16_t minor;
	uint16_t patch;
	uint16_t reserved;
} CuaDriverAbiVersion;

typedef void (*CuaDriverCompletionV1)(void *context, CuaDriverStatus status,
                                      CuaDriverBuffer result, CuaDriverBuffer error);

typedef CuaDriverStatus (*cua_abi_version_v1_t)(CuaDriverAbiVersion *out_version);
typedef bool (*cua_abi_compatible_v1_t)(uint16_t major, uint16_t minor);
typedef void (*cua_buffer_free_v1_t)(CuaDriverBuffer *buffer);
typedef CuaDriverStatus (*cua_create_v1_t)(const uint8_t *options_json, size_t options_len,
                                            void **out_handle, CuaDriverBuffer *out_error);
typedef void (*cua_destroy_v1_t)(void **handle);
typedef CuaDriverStatus (*cua_list_tools_json_v1_t)(void *handle, CuaDriverBuffer *out_json,
                                                    CuaDriverBuffer *out_error);
typedef CuaDriverStatus (*cua_invoke_v1_t)(void *handle, const uint8_t *name, size_t name_len,
                                           const uint8_t *arguments_json, size_t arguments_len,
                                           CuaDriverCompletionV1 callback, void *context,
                                           void **out_operation, CuaDriverBuffer *out_error);
typedef CuaDriverStatus (*cua_shutdown_v1_t)(void *handle, CuaDriverCompletionV1 callback,
                                             void *context, void **out_operation,
                                             CuaDriverBuffer *out_error);
typedef void (*cua_operation_cancel_v1_t)(void *operation);
typedef void (*cua_operation_release_v1_t)(void **operation);

static cua_abi_version_v1_t p_abi_version;
static cua_abi_compatible_v1_t p_abi_compatible;
static cua_buffer_free_v1_t p_buffer_free;
static cua_create_v1_t p_create;
static cua_destroy_v1_t p_destroy;
static cua_list_tools_json_v1_t p_list_tools_json;
static cua_invoke_v1_t p_invoke;
static cua_shutdown_v1_t p_shutdown;
static cua_operation_cancel_v1_t p_operation_cancel;
static cua_operation_release_v1_t p_operation_release;

// cua_bind_all resolves every symbol; returns false on the first miss. A
// library missing a single entry point is rejected rather than half-used.
#ifdef _WIN32
static void *cua_open_library(const char *path) { return (void *)LoadLibraryA(path); }
static void *cua_symbol(void *dl, const char *name) { return (void *)GetProcAddress((HMODULE)dl, name); }
#else
static void *cua_open_library(const char *path) { return dlopen(path, RTLD_NOW|RTLD_LOCAL); }
static void *cua_symbol(void *dl, const char *name) { return dlsym(dl, name); }
#endif

static bool cua_bind_all(void *dl) {
	p_abi_version = (cua_abi_version_v1_t)cua_symbol(dl, "cua_driver_abi_version_v1");
	if (!p_abi_version) return false;
	p_abi_compatible = (cua_abi_compatible_v1_t)cua_symbol(dl, "cua_driver_abi_is_compatible_v1");
	if (!p_abi_compatible) return false;
	p_buffer_free = (cua_buffer_free_v1_t)cua_symbol(dl, "cua_driver_buffer_free_v1");
	if (!p_buffer_free) return false;
	p_create = (cua_create_v1_t)cua_symbol(dl, "cua_driver_create_v1");
	if (!p_create) return false;
	p_destroy = (cua_destroy_v1_t)cua_symbol(dl, "cua_driver_destroy_v1");
	if (!p_destroy) return false;
	p_list_tools_json = (cua_list_tools_json_v1_t)cua_symbol(dl, "cua_driver_list_tools_json_v1");
	if (!p_list_tools_json) return false;
	p_invoke = (cua_invoke_v1_t)cua_symbol(dl, "cua_driver_invoke_v1");
	if (!p_invoke) return false;
	p_shutdown = (cua_shutdown_v1_t)cua_symbol(dl, "cua_driver_shutdown_v1");
	if (!p_shutdown) return false;
	p_operation_cancel = (cua_operation_cancel_v1_t)cua_symbol(dl, "cua_driver_operation_cancel_v1");
	if (!p_operation_cancel) return false;
	p_operation_release = (cua_operation_release_v1_t)cua_symbol(dl, "cua_driver_operation_release_v1");
	if (!p_operation_release) return false;
	return true;
}

static CuaDriverStatus go_abi_version(CuaDriverAbiVersion *v) { return p_abi_version(v); }
static bool go_abi_compatible(uint16_t major, uint16_t minor) { return p_abi_compatible(major, minor); }
static void go_buffer_free(CuaDriverBuffer *b) { p_buffer_free(b); }
static CuaDriverStatus go_create(const uint8_t *o, size_t n, void **h, CuaDriverBuffer *e) {
	return p_create(o, n, h, e);
}
static void go_destroy(void **h) { p_destroy(h); }
static CuaDriverStatus go_list_tools_json(void *h, CuaDriverBuffer *j, CuaDriverBuffer *e) {
	return p_list_tools_json(h, j, e);
}
static CuaDriverStatus go_invoke(void *h, const uint8_t *n, size_t nl, const uint8_t *a,
                                 size_t al, CuaDriverCompletionV1 cb, void *ctx,
                                 void **op, CuaDriverBuffer *e) {
	return p_invoke(h, n, nl, a, al, cb, ctx, op, e);
}
static CuaDriverStatus go_shutdown(void *h, CuaDriverCompletionV1 cb, void *ctx,
                                   void **op, CuaDriverBuffer *e) {
	return p_shutdown(h, cb, ctx, op, e);
}
static void go_operation_cancel(void *op) { p_operation_cancel(op); }
static void go_operation_release(void **op) { p_operation_release(op); }

// CuaCompletion is one call's own answer: the driver may finish a call after
// its caller gave up and another one started.
typedef struct {
	uintptr_t handle;
	CuaDriverStatus status;
	CuaDriverBuffer result;
	CuaDriverBuffer error;
} CuaCompletion;

extern void goCuaCompleted(uintptr_t handle);
static void cua_on_complete(void *ctx, CuaDriverStatus status,
                             CuaDriverBuffer result, CuaDriverBuffer error) {
	CuaCompletion *c = ctx;
	c->status = status;
	c->result = result;
	c->error = error;
	goCuaCompleted(c->handle);
}
static CuaDriverCompletionV1 cua_completion(void) { return cua_on_complete; }
*/
import "C"

import (
	"context"
	"errors"
	"fmt"
	"github.com/MoeForge/moego/base64"
	"github.com/MoeForge/moego/json"
	"os"
	"path/filepath"
	"runtime"
	"runtime/cgo"
	"strconv"
	"strings"
	"sync"
	"time"
	"unsafe"
)

func base64Decode(s string) ([]byte, error) { return base64.StdEncoding.DecodeString(s) }

// ABI version this binding was written against. cua_driver_abi_is_compatible_v1
// decides whether a loaded library can serve us.
const (
	abiMajor = 1
	abiMinor = 1
)

// Status codes from the header's CuaDriverStatus enum.
const (
	statusOK        = 0
	statusShutdown  = 4
	statusCancelled = 5
)

// cancelGrace is how long a stopped call waits for the driver, which drains an
// action it has started rather than aborting it.
const cancelGrace = 2 * time.Second

// shutdownDrainTimeout bounds the wait for the driver's asynchronous
// shutdown. Cua drains admitted work before finalizing; a wedged drain must
// not block the server's own shutdown.
const shutdownDrainTimeout = 5 * time.Second

// ErrStopped reports that a call was cancelled. The action's completion is
// deliberately NOT reported as unknown here; see CancelledError.
var ErrStopped = errors.New("computer use stopped before the action completed")

// CancelledError means the operation was cancelled mid-flight. The underlying
// action may still have taken effect, so callers must inspect fresh state
// rather than retry blindly. This wording is the contract the reference hosts
// use and the driver's own skill repeats: "An interrupted action may have
// completed."
type CancelledError struct {
	// Unknown reports that the operation was already admitted when it was
	// cancelled, so its effect cannot be determined.
	Unknown bool
}

func (e *CancelledError) Error() string {
	if e.Unknown {
		return "computer use stopped; action completion is unknown. Inspect fresh state before retrying."
	}
	return "computer use stopped before the action started."
}

func (e *CancelledError) Unwrap() error { return ErrStopped }

// StatusError is a non-OK status from the ABI.
type StatusError struct {
	Status int32
	Detail string
}

func (e *StatusError) Error() string {
	if e.Detail != "" {
		return fmt.Sprintf("cua driver failed (status %d): %s", e.Status, e.Detail)
	}
	return fmt.Sprintf("cua driver failed (status %d)", e.Status)
}

func (e *StatusError) Cancelled() bool {
	return e.Status == statusCancelled || e.Status == statusShutdown
}

var (
	loadOnce sync.Once
	bound    bool
	loadErr  error
)

// libraryNames are the per-platform file names, matching what Cua's own
// installer stages next to the driver binary.
func libraryNames() []string {
	switch runtime.GOOS {
	case "darwin":
		return []string{"libcua_driver_sdk.dylib"}
	case "windows":
		return []string{"cua_driver_sdk.dll"}
	default:
		return []string{"libcua_driver_sdk.so"}
	}
}

// LibraryPathOverride returns the configured CUA_DRIVER_LIB_PATH override,
// rejecting a relative path. A computer-use library resolved against an
// ambient location is an attack surface rather than a convenience, so a
// relative override is refused instead of being resolved against whatever the
// process happens to have as its working directory.
//
// Exported separately from Load so a status endpoint can report the configured
// path without triggering a library load.
func LibraryPathOverride() (string, error) {
	p := strings.TrimSpace(os.Getenv("CUA_DRIVER_LIB_PATH"))
	if p == "" {
		return "", nil
	}
	if !filepath.IsAbs(p) {
		return "", fmt.Errorf("CUA_DRIVER_LIB_PATH must be an absolute path, got %q", p)
	}
	return p, nil
}

// candidates lists the library locations tried, in order. Only fixed
// locations are considered, never PATH and never an ambient search: an
// explicit absolute override first, then beside our own binary (installed
// layout), then the repo layouts for dev servers and test binaries, then the
// system library dir. A relative env override is refused outright rather
// than resolved against whatever the process has as its working directory.
func candidates() ([]string, error) {
	override, err := LibraryPathOverride()
	if err != nil {
		return nil, err
	}
	var out []string
	if override != "" {
		out = append(out, override)
	}
	var exeDir string
	if exe, err := os.Executable(); err == nil {
		exeDir = filepath.Dir(exe)
	}
	cwd, _ := os.Getwd()
	seen := map[string]bool{}
	for _, path := range candidatePaths(exeDir, cwd, libraryNames()) {
		if !seen[path] {
			seen[path] = true
			out = append(out, path)
		}
	}
	return out, nil
}

// candidatePaths lists locations for one executable directory and one working
// directory, in priority order. The working-directory forms exist because a
// dev server (`go run`) executes from a temp dir: without them the vendored
// library beside the repo is invisible, which is exactly how fff's
// third_party fallback earns its keep. Ancestors are walked so test binaries
// (whose working directory is their package dir) resolve the same tree.
func candidatePaths(exeDir, cwd string, names []string) []string {
	var out []string
	if exeDir != "" {
		for _, n := range names {
			out = append(out,
				filepath.Join(exeDir, n),
				filepath.Join(exeDir, "third_party", "cua", n),
			)
		}
	}
	dir := cwd
	for i := 0; i < 8 && dir != "" && dir != "."; i++ {
		for _, n := range names {
			out = append(out,
				filepath.Join(dir, "third_party", "cua", n),
				filepath.Join(dir, "apps", "server-go", "third_party", "cua", n),
			)
		}
		parent := filepath.Dir(dir)
		if parent == dir {
			break
		}
		dir = parent
	}
	for _, n := range names {
		out = append(out, filepath.Join("/usr/local/lib", n))
	}
	return out
}

// Load resolves the Cua Driver library at runtime. It is safe to call
// repeatedly; the attempt happens once.
func Load() error {
	loadOnce.Do(func() {
		// An explicit off switch beats every candidate: operators can force
		// computer use off without uninstalling the library, and tests can
		// force absence without depending on what happens to be on disk.
		if disabled, _ := strconv.ParseBool(os.Getenv("CUA_DRIVER_DISABLED")); disabled {
			loadErr = errors.New("cua driver disabled by CUA_DRIVER_DISABLED")
			return
		}
		paths, err := candidates()
		if err != nil {
			loadErr = err
			return
		}
		var handle unsafe.Pointer
		for _, path := range paths {
			if _, err := os.Stat(path); err != nil {
				continue
			}
			cpath := C.CString(path)
			h := C.cua_open_library(cpath)
			C.free(unsafe.Pointer(cpath))
			if h != nil {
				handle = h
				break
			}
		}
		if handle == nil {
			loadErr = fmt.Errorf("cua driver library not found (set CUA_DRIVER_LIB_PATH)")
			return
		}
		if !bool(C.cua_bind_all(handle)) {
			loadErr = fmt.Errorf("cua driver library missing required ABI symbols")
			return
		}
		if err := checkABI(); err != nil {
			loadErr = err
			return
		}
		bound = true
	})
	return loadErr
}

// checkABI verifies the loaded library can serve callers built for our
// major.minor. A newer patch is fine; a different minor is not.
func checkABI() error {
	version := C.CuaDriverAbiVersion{
		struct_size: C.uint32_t(unsafe.Sizeof(C.CuaDriverAbiVersion{})),
	}
	if status := C.go_abi_version(&version); status != statusOK {
		return fmt.Errorf("cua driver abi version call failed (status %d)", int32(status))
	}
	if !bool(C.go_abi_compatible(C.uint16_t(abiMajor), C.uint16_t(abiMinor))) {
		return fmt.Errorf("cua driver ABI %d.%d is required, found %d.%d",
			abiMajor, abiMinor, uint16(version.major), uint16(version.minor))
	}
	return nil
}

// ABIVersion is the loaded library's reported ABI.
func ABIVersion() (major, minor, patch int, err error) {
	if err := Load(); err != nil {
		return 0, 0, 0, err
	}
	version := C.CuaDriverAbiVersion{
		struct_size: C.uint32_t(unsafe.Sizeof(C.CuaDriverAbiVersion{})),
	}
	if status := C.go_abi_version(&version); status != statusOK {
		return 0, 0, 0, &StatusError{Status: int32(status)}
	}
	return int(version.major), int(version.minor), int(version.patch), nil
}

// ContentPart is one item of a tool result's content array. Image parts carry
// raw bytes; Text carries the string. Unknown types are ignored by the
// converters, so they are kept as raw JSON rather than dropped.
type ContentPart struct {
	Type     string          `json:"type"`
	Text     string          `json:"text,omitempty"`
	Data     []byte          `json:"-"`
	MIMEType string          `json:"mimeType,omitempty"`
	URI      string          `json:"uri,omitempty"`
	Name     string          `json:"name,omitempty"`
	Extra    json.RawMessage `json:"-"`
}

// ToolResult is one Cua tool result, mirroring the driver's envelope.
type ToolResult struct {
	Content           []ContentPart   `json:"content,omitempty"`
	StructuredContent json.RawMessage `json:"structuredContent,omitempty"`
	IsError           bool            `json:"isError,omitempty"`
	ErrorCode         string          `json:"error_code,omitempty"`
}

// ToolDef is one entry of the driver's advertised inventory.
type ToolDef struct {
	Name         string          `json:"name"`
	Description  string          `json:"description,omitempty"`
	InputSchema  json.RawMessage `json:"inputSchema,omitempty"`
	Capabilities []string        `json:"capabilities,omitempty"`
}

// ToolInventory is the parsed `tools/list` payload.
type ToolInventory struct {
	Tools []ToolDef `json:"tools"`
}

func takeBuffer(buf C.CuaDriverBuffer) []byte {
	if buf.data == nil || buf.len == 0 {
		return nil
	}
	return C.GoBytes(unsafe.Pointer(buf.data), C.int(buf.len))
}

// freeBuffer releases a caller-owned buffer. Freeing an empty buffer is
// harmless per the header, so this is safe to defer unconditionally.
func freeBuffer(buf *C.CuaDriverBuffer) { C.go_buffer_free(buf) }

func statusError(status int32, detail []byte) error {
	if status == statusOK {
		return nil
	}
	return &StatusError{Status: status, Detail: strings.TrimSpace(string(detail))}
}

// Driver is one in-process Cua Driver runtime. Cua owns process-global UI and
// executor threads, so a driver is expected to be long-lived: create one and
// keep it.
type Driver struct {
	mu     sync.Mutex
	handle unsafe.Pointer
	// turn is held by the running call: all chats drive one screen.
	turn chan struct{}
}

// RuntimeAuthorizationOptions configures the driver's runtime permission
// ceiling (AbiRuntimeAuthorizationOptions in cua_driver_abi.h).
type RuntimeAuthorizationOptions struct {
	AllowedModes             []string `json:"allowed_modes,omitempty"`
	CompatibilityMode        string   `json:"compatibility_mode"`
	UnrestrictedAcknowledged bool     `json:"unrestricted_acknowledged,omitempty"`
	MaxSessionTTLSeconds     uint64   `json:"max_session_ttl_seconds"`
	MaxIdleTTLSeconds        uint64   `json:"max_idle_ttl_seconds"`
}

// Options are the runtime creation options. Only fields Cua documents are
// exposed; it fails closed on unknown keys.
type Options struct {
	// ClaudeCodeCompatibility reshapes `screenshot` to the Claude Code
	// computer-use shape. Off by default.
	ClaudeCodeCompatibility bool
	// Authorization sets the runtime authorization ceiling.
	Authorization *RuntimeAuthorizationOptions
}

// Open loads the library and creates a driver handle.
func Open(opts Options) (*Driver, error) {
	if err := Load(); err != nil {
		return nil, err
	}
	EnsureHostEnv()
	EnsureTelemetryOff()
	payload := map[string]any{}
	if opts.ClaudeCodeCompatibility {
		payload["claude_code_compatibility"] = true
	}
	if opts.Authorization != nil {
		payload["authorization"] = opts.Authorization
	}
	encoded, err := json.Marshal(payload)
	if err != nil {
		return nil, err
	}

	var handle unsafe.Pointer
	var errBuf C.CuaDriverBuffer
	defer freeBuffer(&errBuf)
	status := C.go_create(
		(*C.uint8_t)(unsafe.Pointer(&encoded[0])), C.size_t(len(encoded)),
		&handle, &errBuf,
	)
	if err := statusError(int32(status), takeBuffer(errBuf)); err != nil {
		return nil, err
	}
	if handle == nil {
		return nil, errors.New("cua driver create returned a null handle")
	}
	return &Driver{handle: handle, turn: make(chan struct{}, 1)}, nil
}

// ListTools returns the canonical advertised tool inventory.
func (d *Driver) ListTools() ([]ToolDef, error) {
	raw, err := d.callJSON(func(handle unsafe.Pointer, out, errBuf *C.CuaDriverBuffer) C.CuaDriverStatus {
		return C.go_list_tools_json(handle, out, errBuf)
	})
	if err != nil {
		return nil, err
	}
	// The inventory is either a bare array or an object with a tools array,
	// depending on the driver version, so accept both shapes.
	var inv ToolInventory
	if err := json.Unmarshal(raw, &inv); err == nil && len(inv.Tools) > 0 {
		return inv.Tools, nil
	}
	var list []ToolDef
	if err := json.Unmarshal(raw, &list); err != nil {
		return nil, fmt.Errorf("could not parse the tool inventory: %w", err)
	}
	return list, nil
}

func (d *Driver) callJSON(call func(unsafe.Pointer, *C.CuaDriverBuffer, *C.CuaDriverBuffer) C.CuaDriverStatus) (json.RawMessage, error) {
	if d == nil {
		return nil, errors.New("cua driver is not open")
	}
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.handle == nil {
		return nil, errors.New("cua driver is closed")
	}
	var out, errBuf C.CuaDriverBuffer
	defer freeBuffer(&out)
	defer freeBuffer(&errBuf)
	status := call(d.handle, &out, &errBuf)
	raw := takeBuffer(out)
	if err := statusError(int32(status), takeBuffer(errBuf)); err != nil {
		return nil, err
	}
	if len(raw) == 0 {
		return nil, nil
	}
	return json.RawMessage(raw), nil
}

// completion is a CuaCompletion the driver fills in, and done once it has.
type completion struct {
	c         *C.CuaCompletion
	operation unsafe.Pointer
	done      chan struct{}
}

func newCompletion() *completion {
	p := &completion{c: (*C.CuaCompletion)(C.calloc(1, C.sizeof_CuaCompletion)), done: make(chan struct{})}
	p.c.handle = C.uintptr_t(cgo.NewHandle(p.done))
	return p
}

//export goCuaCompleted
func goCuaCompleted(handle C.uintptr_t) {
	close(cgo.Handle(handle).Value().(chan struct{}))
}

// free must wait for done once the driver has accepted the operation.
func (p *completion) free() {
	C.go_operation_release(&p.operation)
	cgo.Handle(p.c.handle).Delete()
	freeBuffer(&p.c.result)
	freeBuffer(&p.c.error)
	C.free(unsafe.Pointer(p.c))
}

// wait reports whether the operation completed in time. Afterwards p belongs
// to the caller only when it did.
func (p *completion) wait(limit time.Duration) bool {
	timer := time.NewTimer(limit)
	defer timer.Stop()
	select {
	case <-p.done:
		return true
	case <-timer.C:
		go func() {
			<-p.done
			p.free()
		}()
		return false
	}
}

// Call invokes one tool by name, one call at a time. Ending ctx cancels an
// admitted call instead of waiting for it to finish.
func (d *Driver) Call(ctx context.Context, name string, args map[string]any) (*ToolResult, error) {
	if d == nil {
		return nil, errors.New("cua driver is not open")
	}
	encoded, err := json.Marshal(args)
	if err != nil {
		return nil, err
	}
	select {
	case d.turn <- struct{}{}:
		defer func() { <-d.turn }()
	case <-ctx.Done():
		return nil, &CancelledError{}
	}

	cName := C.CBytes([]byte(name))
	defer C.free(cName)
	cArgs := C.CBytes(encoded)
	defer C.free(cArgs)

	p := newCompletion()
	var errBuf C.CuaDriverBuffer
	d.mu.Lock()
	if d.handle == nil {
		d.mu.Unlock()
		p.free()
		return nil, errors.New("cua driver is closed")
	}
	status := C.go_invoke(
		d.handle,
		(*C.uint8_t)(cName), C.size_t(len(name)),
		(*C.uint8_t)(cArgs), C.size_t(len(encoded)),
		C.cua_completion(), unsafe.Pointer(p.c),
		&p.operation, &errBuf,
	)
	d.mu.Unlock()
	if status != statusOK {
		// A rejected admission never invokes the completion callback.
		detail := takeBuffer(errBuf)
		freeBuffer(&errBuf)
		p.free()
		return nil, statusError(int32(status), detail)
	}

	select {
	case <-p.done:
	case <-ctx.Done():
		C.go_operation_cancel(p.operation)
		if p.wait(cancelGrace) {
			p.free()
		}
		return nil, &CancelledError{Unknown: true}
	}
	defer p.free()
	if err := statusError(int32(p.c.status), takeBuffer(p.c.error)); err != nil {
		var se *StatusError
		if errors.As(err, &se) && se.Cancelled() {
			return nil, &CancelledError{Unknown: true}
		}
		return nil, err
	}
	return parseResult(takeBuffer(p.c.result))
}

// Shutdown stops admission, drains the running call, and finalizes the runtime.
func (d *Driver) Shutdown() error {
	if d == nil {
		return nil
	}
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.handle == nil {
		return nil
	}
	p := newCompletion()
	var errBuf C.CuaDriverBuffer
	defer freeBuffer(&errBuf)
	status := C.go_shutdown(d.handle,
		C.cua_completion(), unsafe.Pointer(p.c),
		&p.operation, &errBuf)
	d.handle = nil
	// Bound the wait: a stuck drain must not wedge the server's shutdown.
	if status != statusOK || p.wait(shutdownDrainTimeout) {
		p.free()
	}
	return statusError(int32(status), takeBuffer(errBuf))
}

// parseResult decodes the driver's JSON envelope. Image data arrives base64
// encoded and is decoded here so the converter receives raw bytes.
func parseResult(raw []byte) (*ToolResult, error) {
	if len(raw) == 0 {
		return &ToolResult{}, nil
	}
	// Decode into a loose shape first: content items carry different fields
	// per type and unknown keys must survive untouched.
	var envelope struct {
		Content []struct {
			Type     string `json:"type"`
			Text     string `json:"text"`
			Data     string `json:"data"`
			MIMEType string `json:"mimeType"`
			URI      string `json:"uri"`
			Name     string `json:"name"`
		} `json:"content"`
		StructuredContent json.RawMessage `json:"structuredContent"`
		IsError           bool            `json:"isError"`
		ErrorCode         string          `json:"error_code"`
	}
	if err := json.Unmarshal(raw, &envelope); err != nil {
		return nil, fmt.Errorf("could not parse the tool result: %w", err)
	}
	result := &ToolResult{
		StructuredContent: envelope.StructuredContent,
		IsError:           envelope.IsError,
		ErrorCode:         envelope.ErrorCode,
	}
	for _, item := range envelope.Content {
		part := ContentPart{
			Type:     item.Type,
			Text:     item.Text,
			MIMEType: item.MIMEType,
			URI:      item.URI,
			Name:     item.Name,
		}
		if item.Data != "" {
			decoded, err := base64Decode(item.Data)
			if err != nil {
				return nil, fmt.Errorf("image data in %s result is not valid base64: %w", item.Type, err)
			}
			part.Data = decoded
		}
		result.Content = append(result.Content, part)
	}
	return result, nil
}
