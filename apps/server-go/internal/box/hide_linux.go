//go:build linux

package box

import "os/exec"

func hideRule(path string, dir bool) []string {
	if dir {
		return []string{"--tmpfs", path}
	}
	return []string{"--ro-bind", "/dev/null", path}
}

func hideArgv(argv, rules []string) ([]string, bool) {
	path, err := exec.LookPath("bwrap")
	if err != nil {
		return argv, false
	}
	// Its own user namespace, so /proc/<pid>/root of Console's process does not
	// lead back to the hidden folders.
	args := append([]string{path, "--unshare-user-try", "--dev-bind", "/", "/"}, rules...)
	return append(append(args, "--die-with-parent", "--"), argv...), true
}
