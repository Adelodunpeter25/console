//go:build darwin

package box

import "strings"

func hideRule(path string, _ bool) []string {
	escaped := strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(path)
	return []string{`(deny file-read* file-write* (subpath "` + escaped + `"))`}
}
