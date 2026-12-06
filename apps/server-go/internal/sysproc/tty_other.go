//go:build !linux && !darwin && !windows

package sysproc

import "os"

// IsTerminal falls back to the character-device check, which is the best
// signal this platform offers. /dev/null is a character device, so a caller
// that must not prompt blindly should also honour an explicit flag.
func IsTerminal(fd uintptr) bool {
	file := os.NewFile(fd, "fd")
	if file == nil {
		return false
	}
	fi, err := file.Stat()
	return err == nil && fi.Mode()&os.ModeCharDevice != 0
}
