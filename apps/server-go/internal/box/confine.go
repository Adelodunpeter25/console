// Command confinement: writes are allowed inside the box, refused outside it.
// Reads and network stay open so builds and package installs work as usual.
// The wrapper fails closed: when this machine has no confinement backend,
// callers get an error instead of an unrestricted command.
package box

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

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
	cmd.Env = append(os.Environ(), "TMPDIR="+tmp, "TMP="+tmp, "TEMP="+tmp)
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

// ExecChild replaces this process with argv under the confinement configured
// by Command. The spike binary exposes it as --box-exec.
func ExecChild(root string, argv []string) error {
	if len(argv) == 0 {
		return fmt.Errorf("box exec needs a command")
	}
	return execChild(root, argv)
}

func shellQuote(path string) string {
	return "'" + strings.ReplaceAll(path, "'", `'\''`) + "'"
}
