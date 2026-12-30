//go:build darwin

package box

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"

	"golang.org/x/sys/unix"
)

// macOS tools use the per-user Darwin temp and cache dirs (confstr
// _DARWIN_USER_TEMP_DIR / _DARWIN_USER_CACHE_DIR) rather than TMPDIR or
// XDG_CACHE_HOME, so writes there must be allowed. clang's module cache and
// swift-package-manager both live in the cache dir. Seatbelt matches rules
// against the resolved path, so symlinks (/tmp, /var) must be resolved first.
var darwinUserDirs = sync.OnceValue(func() []string {
	var dirs []string
	for _, key := range []string{"DARWIN_USER_TEMP_DIR", "DARWIN_USER_CACHE_DIR"} {
		out, err := exec.Command("/usr/bin/getconf", key).Output()
		if err != nil {
			continue
		}
		dir, err := filepath.EvalSymlinks(strings.TrimSpace(string(out)))
		if err != nil {
			continue
		}
		dirs = append(dirs, dir)
	}
	return dirs
})

func Supported() bool {
	_, err := exec.LookPath("sandbox-exec")
	return err == nil
}

func homeDir() string {
	dir, _ := os.UserHomeDir()
	return dir
}

func wrap(argv []string, root string) ([]string, error) {
	path, err := exec.LookPath("sandbox-exec")
	if err != nil {
		return nil, ErrUnsupported
	}
	escaped := strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(root)
	if resolved, err := filepath.EvalSymlinks(root); err == nil {
		escaped = strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(resolved)
	}
	var b strings.Builder
	fmt.Fprintf(&b, `(version 1)
	(allow default)
	(deny file-write*)
	; xcodebuild and simctl have no env hook for their data paths, so these host
	; locations must be writable for iOS work inside a box. Shared across boxes.
	(allow file-write* (subpath %q) (literal "/dev/null") (regex #"^/dev/tty") (regex #"^/dev/fd/")`, escaped)
	for _, dir := range darwinUserDirs() {
		fmt.Fprintf(&b, ` (subpath %q)`, dir)
	}
	fmt.Fprintf(&b, ` (subpath %q) (subpath %q) (subpath %q))`,
		escapedString(filepath.Join(homeDir(), "Library", "Developer")),
		escapedString(filepath.Join(homeDir(), "Library", "Caches", "org.swift.swiftpm")),
		escapedString(filepath.Join(homeDir(), "Library", "org.swift.swiftpm")))
	return append([]string{path, "-p", b.String()}, argv...), nil
}

func escapedString(s string) string {
	return strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(s)
}

func execChild(_ string, argv []string) error {
	path, err := exec.LookPath(argv[0])
	if err != nil {
		return err
	}
	return unix.Exec(path, argv, os.Environ())
}
