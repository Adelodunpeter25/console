//go:build !linux && !darwin && !windows

package sysproc

import "time"

// ProcessStart is unsupported on this platform: callers fall back to a plain
// liveness check and report the uptime as unknown.
func ProcessStart(pid int) (time.Time, bool) {
	return time.Time{}, false
}
