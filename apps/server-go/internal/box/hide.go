package box

import (
	"os"
	"os/exec"
	"path/filepath"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Hide returns argv wrapped so the command cannot read or write paths, while
// everything else stays as it was. ok is false, and argv unchanged, when this
// machine has no way to do it. Paths that do not exist are left out.
func Hide(argv, paths []string) (wrapped []string, ok bool) {
	rules := HideRules(paths)
	if len(rules) == 0 || !CanHide() {
		return argv, false
	}
	return hideArgv(argv, rules)
}

// HideRules is the part of a sandbox's own rules that hides paths, for a
// command that already runs in one: bwrap arguments on Linux, profile clauses
// on macOS.
func HideRules(paths []string) []string {
	var rules []string
	for _, path := range paths {
		real, err := filepath.EvalSymlinks(path)
		if err != nil {
			continue
		}
		info, err := os.Stat(real)
		if err != nil {
			continue
		}
		rules = append(rules, hideRule(real, info.IsDir())...)
	}
	return rules
}

// CanHide reports whether Hide works here. It checks once, by hiding a real
// file: a tool that is installed may still be refused by the system.
var CanHide = sync.OnceValue(func() bool {
	dir, err := os.MkdirTemp("", ".console-hide-probe-")
	if err != nil {
		return false
	}
	defer os.RemoveAll(dir)
	secret := filepath.Join(dir, "secret")
	if os.WriteFile(secret, []byte("x"), 0o600) != nil {
		return false
	}
	run := func(command string) bool {
		argv, ok := hideArgv(utils.ShellArgv(command), HideRules([]string{dir}))
		return ok && exec.Command(argv[0], argv[1:]...).Run() == nil
	}
	return run("true") && !run("cat "+shellQuote(secret))
})
