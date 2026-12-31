package box

import (
	"os"
	"path/filepath"
)

// HideRules is the part of a sandbox's own rules that hides paths, for a
// command that already runs in one: bwrap arguments on Linux, profile clauses
// on macOS. It exists for commands already inside a sandbox (plan mode);
// full-access remote commands are not wrapped, and their sign-ins are
// protected by scrubbing values from what reaches the caller instead.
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
