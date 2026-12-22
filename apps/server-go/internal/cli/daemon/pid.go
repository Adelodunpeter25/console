// PID file management and process control.
package daemon

import (
	"fmt"
	"os"
	"strconv"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
)

// Record is one daemon PID file: the process id plus the instant that process
// started.
//
// The start time is what makes the file trustworthy. A pid alone is not an
// identity — after a reboot, or once a machine recycles pids, the recorded
// number belongs to some unrelated process, and a bare liveness check would
// then report that stranger as "the daemon" and signal it on stop.
type Record struct {
	Pid   int
	Start time.Time
}

// String renders the file's one line: "<pid> <unix-seconds>".
func (r Record) String() string {
	start := ""
	if !r.Start.IsZero() {
		start = strconv.FormatInt(r.Start.Unix(), 10)
	}
	return fmt.Sprintf("%d %s", r.Pid, start)
}

// Alive reports whether the process this record names is still the one
// running: it exists, and its start time matches. A record without a start
// time degrades to a plain liveness check, which is the best a legacy file —
// or a platform without start times — can offer.
func (r Record) Alive() bool {
	if r.Pid <= 0 || !sysproc.Alive(r.Pid) {
		return false
	}
	if r.Start.IsZero() {
		return true
	}
	start, ok := sysproc.ProcessStart(r.Pid)
	if !ok {
		// The start time is unavailable (an unreadable /proc, a platform
		// without the primitive). The pid is still live, so trust it rather
		// than orphaning a daemon the operator cannot then stop.
		return true
	}
	// Second resolution only: the record is stored as Unix seconds, so
	// comparing full precision would never match and would declare every
	// daemon dead.
	return start.Unix() == r.Start.Unix()
}

// Uptime reports how long the recorded process has been running.
func (r Record) Uptime() (time.Duration, bool) {
	if r.Pid <= 0 {
		return 0, false
	}
	start, ok := sysproc.ProcessStart(r.Pid)
	if !ok {
		return 0, false
	}
	return time.Since(start), true
}

// WritePidFile records the daemon's pid and start time.
func WritePidFile(pid int) error {
	if err := EnsureConsoleDir(); err != nil {
		return err
	}
	start, _ := sysproc.ProcessStart(pid)
	return os.WriteFile(pidFilePath(ConsoleDir()), []byte(Record{Pid: pid, Start: start}.String()), 0o644)
}

// ReadPidFile reads the record in dir, or a zero Record if it is
// absent/unreadable. A file written by an older build holds only the pid.
func ReadPidFile(dir string) Record {
	data, err := os.ReadFile(pidFilePath(dir))
	if err != nil {
		return Record{}
	}
	fields := strings.Fields(string(data))
	if len(fields) == 0 {
		return Record{}
	}
	pid, err := strconv.Atoi(fields[0])
	if err != nil || pid <= 0 {
		return Record{}
	}
	rec := Record{Pid: pid}
	if len(fields) > 1 {
		if secs, err := strconv.ParseInt(fields[1], 10, 64); err == nil {
			rec.Start = time.Unix(secs, 0)
		}
	}
	return rec
}

// RemovePidFile deletes dir/daemon.pid if present.
func RemovePidFile(dir string) {
	_ = os.Remove(pidFilePath(dir))
}

// removePidFileFor deletes whichever storage dir's PID file holds pid.
func removePidFileFor(pid int) {
	for _, dir := range []string{ConsoleDir(), AlternateConsoleDir()} {
		if ReadPidFile(dir).Pid == pid {
			RemovePidFile(dir)
		}
	}
}

// KillDaemon sends SIGTERM, waits up to 15s for graceful exit, then SIGKILL.
// Removes whichever PID file held pid once it's confirmed gone.
func KillDaemon(pid int) error {
	if err := sysproc.TermProcess(pid); err != nil {
		return err
	}
	for i := 0; i < 150; i++ {
		time.Sleep(100 * time.Millisecond)
		if !sysproc.Alive(pid) {
			removePidFileFor(pid)
			return nil
		}
	}
	_ = sysproc.KillProcess(pid)
	removePidFileFor(pid)
	return nil
}
