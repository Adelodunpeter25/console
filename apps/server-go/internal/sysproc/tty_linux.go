//go:build linux

package sysproc

import "golang.org/x/sys/unix"

// IsTerminal reports whether fd is a terminal.
//
// A character device is not enough: /dev/null is one, so a command that
// decides "interactive, prompt the user" from the file mode alone prompts
// into the void whenever it is run with stdin redirected.
func IsTerminal(fd uintptr) bool {
	_, err := unix.IoctlGetTermios(int(fd), unix.TCGETS)
	return err == nil
}
