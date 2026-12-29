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

// macOS mktemp and friends use the per-user Darwin temp dir (confstr
// _DARWIN_USER_TEMP_DIR), not TMPDIR, so writes there must be allowed.
// Seatbelt matches rules against the resolved path, so symlinks (/tmp,
// /var) must be resolved first. Empty string means it could not be resolved.
var darwinTempDir = sync.OnceValue(func() string {
	out, err := exec.Command("/usr/bin/getconf", "DARWIN_USER_TEMP_DIR").Output()
	if err != nil {
		return ""
	}
	dir, err := filepath.EvalSymlinks(strings.TrimSpace(string(out)))
	if err != nil {
		return ""
	}
	return dir
})

func Supported() bool {
	_, err := exec.LookPath("sandbox-exec")
	return err == nil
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
	allowTemp := ""
	if dir := darwinTempDir(); dir != "" {
		allowTemp = fmt.Sprintf(` (subpath %q)`, dir)
	}
	profile := fmt.Sprintf(`(version 1)
	(allow default)
	(deny file-write*)
	(allow file-write* (subpath %q)%s (literal "/dev/null") (regex #"^/dev/tty") (regex #"^/dev/fd/"))`, escaped, allowTemp)
	return append([]string{path, "-p", profile}, argv...), nil
}

func execChild(_ string, argv []string) error {
	path, err := exec.LookPath(argv[0])
	if err != nil {
		return err
	}
	return unix.Exec(path, argv, os.Environ())
}
