//go:build linux

package sysproc

import (
	"os"
	"strconv"
	"strings"
	"time"
)

// clockTicks is USER_HZ: the unit /proc reports process start times in. It is
// fixed at 100 on every Linux architecture (it is not the kernel's HZ), so it
// is a constant rather than a sysconf lookup.
var clockTicks time.Duration = 100

// ProcessStart reports when pid started, for uptime and for telling one
// process apart from a later one that reused its pid.
func ProcessStart(pid int) (time.Time, bool) {
	if pid <= 0 {
		return time.Time{}, false
	}
	raw, err := os.ReadFile("/proc/" + strconv.Itoa(pid) + "/stat")
	if err != nil {
		return time.Time{}, false
	}
	// The command name is parenthesised and may itself contain spaces and
	// parentheses, so the fields are counted from the last ')' rather than
	// from the start of the line.
	end := strings.LastIndexByte(string(raw), ')')
	if end < 0 || end+2 >= len(raw) {
		return time.Time{}, false
	}
	fields := strings.Fields(string(raw[end+2:]))
	// fields[0] is field 3 of the stat line (state), so field 22 is fields[19].
	if len(fields) < 20 {
		return time.Time{}, false
	}
	ticks, err := strconv.ParseUint(fields[19], 10, 64)
	if err != nil {
		return time.Time{}, false
	}
	boot, ok := bootTime()
	if !ok {
		return time.Time{}, false
	}
	return boot.Add(time.Duration(ticks) * (time.Second / clockTicks)), true
}

// bootTime reads the kernel's boot timestamp from /proc/stat.
func bootTime() (time.Time, bool) {
	raw, err := os.ReadFile("/proc/stat")
	if err != nil {
		return time.Time{}, false
	}
	for _, line := range strings.Split(string(raw), "\n") {
		rest, ok := strings.CutPrefix(line, "btime ")
		if !ok {
			continue
		}
		secs, err := strconv.ParseInt(strings.TrimSpace(rest), 10, 64)
		if err != nil {
			return time.Time{}, false
		}
		return time.Unix(secs, 0), true
	}
	return time.Time{}, false
}
