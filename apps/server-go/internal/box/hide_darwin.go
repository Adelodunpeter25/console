//go:build darwin

package box

import (
	"os/exec"
	"strings"
)

func hideRule(path string, _ bool) []string {
	escaped := strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(path)
	return []string{`(deny file-read* file-write* (subpath "` + escaped + `"))`}
}

func hideArgv(argv, rules []string) ([]string, bool) {
	path, err := exec.LookPath("sandbox-exec")
	if err != nil {
		return argv, false
	}
	profile := "(version 1)\n(allow default)\n" + strings.Join(rules, "\n")
	return append([]string{path, "-p", profile}, argv...), true
}
