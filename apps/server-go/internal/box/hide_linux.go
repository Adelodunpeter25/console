//go:build linux

package box

func hideRule(path string, dir bool) []string {
	if dir {
		return []string{"--tmpfs", path}
	}
	return []string{"--ro-bind", "/dev/null", path}
}
