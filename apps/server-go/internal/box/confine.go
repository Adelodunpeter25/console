// Command confinement: writes are allowed inside the box, refused outside it.
// Reads and network stay open so builds and package installs work as usual.
// The wrapper fails closed: when this machine has no confinement backend,
// callers get an error instead of an unrestricted command.
package box

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// ErrUnsupported is returned instead of creating an unconfined box when the
// platform has no write boundary.
var ErrUnsupported = errors.New("session boxes are not supported on this platform")

// CommandFor confines argv when cwd is inside a box, and leaves other commands
// alone. Deriving the boundary from cwd means every process path that runs in
// a box gets the same confinement without each caller carrying box metadata.
func CommandFor(argv []string, cwd string) (*exec.Cmd, error) {
	root, ok := RootFor(cwd)
	if !ok {
		return exec.Command(argv[0], argv[1:]...), nil
	}
	return Command(argv, root)
}

// RootFor resolves the box that owns cwd, or reports that cwd is not in one.
func RootFor(cwd string) (string, bool) {
	if cwd == "" {
		return "", false
	}
	abs, err := filepath.Abs(cwd)
	if err != nil {
		return "", false
	}
	rel, err := filepath.Rel(Root(), abs)
	if err != nil || rel == "." || rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) {
		return "", false
	}
	return filepath.Join(Root(), strings.Split(rel, string(filepath.Separator))[0]), true
}

// WithBoxEnv points package caches and temp files inside the box so installs
// and builds work without writing to the user's real home directory.
func WithBoxEnv(env []string, cwd string) []string {
	root, ok := RootFor(cwd)
	if !ok {
		return env
	}
	cache := filepath.Join(root, ".box-cache")
	return setEnv(env, map[string]string{
		"TMPDIR":                filepath.Join(root, ".box-tmp"),
		"TMP":                   filepath.Join(root, ".box-tmp"),
		"TEMP":                  filepath.Join(root, ".box-tmp"),
		"CARGO_HOME":            filepath.Join(cache, "cargo"),
		"GOCACHE":               filepath.Join(cache, "go-build"),
		"GOMODCACHE":            filepath.Join(cache, "go-mod"),
		"NPM_CONFIG_CACHE":      filepath.Join(cache, "npm"),
		"npm_config_store_dir":  filepath.Join(cache, "pnpm"),
		"YARN_CACHE_FOLDER":     filepath.Join(cache, "yarn"),
		"XDG_CACHE_HOME":        filepath.Join(cache, "xdg"),
		"XDG_CONFIG_HOME":       filepath.Join(cache, "xdg-config"),
		"npm_config_userconfig": filepath.Join(cache, "npmrc"),
		"GRADLE_USER_HOME":      filepath.Join(cache, "gradle"),
		// Android writes the debug keystore and its lock file under the
		// Android user home, which signing needs to create.
		"ANDROID_USER_HOME": filepath.Join(cache, "android-user"),
		"ANDROID_AVD_HOME":  filepath.Join(cache, "android-user", "avd"),
	})
}

func setEnv(env []string, overrides map[string]string) []string {
	out := make([]string, 0, len(env)+len(overrides))
	for _, entry := range env {
		name, _, _ := strings.Cut(entry, "=")
		if _, replaced := overrides[name]; !replaced {
			out = append(out, entry)
		}
	}
	for name, value := range overrides {
		out = append(out, name+"="+value)
	}
	return out
}

// Command wraps argv so it runs with boxRoot as its only writable tree.
func Command(argv []string, boxRoot string) (*exec.Cmd, error) {
	abs, err := filepath.Abs(boxRoot)
	if err != nil {
		return nil, err
	}
	root, err := filepath.EvalSymlinks(abs)
	if err != nil {
		return nil, err
	}
	tmp := filepath.Join(root, ".box-tmp")
	if err := os.MkdirAll(tmp, 0o700); err != nil {
		return nil, err
	}
	wrapped, err := wrap(argv, root)
	if err != nil {
		return nil, err
	}
	cmd := exec.Command(wrapped[0], wrapped[1:]...)
	cmd.Env = WithBoxEnv(utils.WithoutDaemonEnv(os.Environ()), root)
	return cmd, nil
}

// Available probes the backend with a real write: one inside the box must
// land and one outside must be refused. A wrapper that exists but does not
// enforce the boundary counts as unavailable.
func Available(root string) bool {
	inside := filepath.Join(root, ".box-probe-inside")
	defer os.Remove(inside)
	insideCmd, err := Command(utils.ShellArgv("printf ok > "+shellQuote(inside)), root)
	if err != nil || insideCmd.Run() != nil {
		return false
	}
	if _, err := os.Stat(inside); err != nil {
		return false
	}

	outsideDir, err := os.MkdirTemp("", ".box-probe-outside-")
	if err != nil {
		return false
	}
	defer os.RemoveAll(outsideDir)
	outside := filepath.Join(outsideDir, "blocked")
	outsideCmd, err := Command(utils.ShellArgv("printf bad > "+shellQuote(outside)), root)
	if err != nil {
		return false
	}
	if err := outsideCmd.Run(); err == nil {
		if _, statErr := os.Stat(outside); statErr == nil {
			return false
		}
	}
	return true
}

// HandleExecFlag runs the hidden --box-exec mode used by Linux wrappers.
// The server and spike binaries both call it before their normal startup,
// because the helper inherits the daemon's environment.
func HandleExecFlag(args []string) (bool, error) {
	if len(args) == 0 || args[0] != "--box-exec" {
		return false, nil
	}
	if len(args) < 3 {
		return true, fmt.Errorf("usage: --box-exec <root> -- <command...>")
	}
	argv := args[2:]
	if argv[0] == "--" {
		argv = argv[1:]
	}
	return true, ExecChild(args[1], argv)
}

// ExecChild replaces this process with argv under the confinement configured
// by Command.
func ExecChild(root string, argv []string) error {
	if len(argv) == 0 {
		return fmt.Errorf("box exec needs a command")
	}
	return execChild(root, argv)
}

func shellQuote(path string) string {
	return "'" + strings.ReplaceAll(path, "'", `'\''`) + "'"
}
