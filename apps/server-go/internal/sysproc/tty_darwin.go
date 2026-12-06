//go:build darwin

package sysproc

import "golang.org/x/sys/unix"

// IsTerminal reports whether fd is a terminal. A character device is not
// enough: /dev/null is one.
func IsTerminal(fd uintptr) bool {
	_, err := unix.IoctlGetTermios(int(fd), unix.TIOCGETA)
	return err == nil
}
