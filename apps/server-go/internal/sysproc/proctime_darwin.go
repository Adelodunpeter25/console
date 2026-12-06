//go:build darwin

package sysproc

import (
	"time"

	"golang.org/x/sys/unix"
)

// ProcessStart reports when pid started, for uptime and for telling one
// process apart from a later one that reused its pid.
func ProcessStart(pid int) (time.Time, bool) {
	if pid <= 0 {
		return time.Time{}, false
	}
	kp, err := unix.SysctlKinfoProc("kern.proc.pid", pid)
	if err != nil || kp == nil {
		return time.Time{}, false
	}
	start := kp.Proc.P_starttime
	return time.Unix(start.Sec, int64(start.Usec)*1000), true
}
