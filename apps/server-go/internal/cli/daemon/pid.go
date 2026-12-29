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

// endWithin waits for the process to exit, and kills it once grace runs out.
func (r Record) endWithin(grace time.Duration) {
	for _, wait := range []time.Duration{grace, time.Second} {
		for deadline := time.Now().Add(wait); time.Now().Before(deadline); time.Sleep(50 * time.Millisecond) {
			if !r.Alive() {
				return
			}
		}
		_ = sysproc.KillProcess(r.Pid)
	}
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
	return os.WriteFile(pidFilePath(ConsoleDir()), []byte(newRecord(pid).String()), 0o644)
}

func newRecord(pid int) Record {
	start, _ := sysproc.ProcessStart(pid)
	return Record{Pid: pid, Start: start}
}

// ReadPidFile reads the record in dir, or a zero Record if it is
// absent/unreadable. A file written by an older build holds only the pid.
func ReadPidFile(dir string) Record { return readRecord(pidFilePath(dir)) }

func readRecord(path string) Record {
	data, err := os.ReadFile(path)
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

// RemovePidFileOf deletes the active directory's PID file if it still names pid.
func RemovePidFileOf(pid int) {
	if ReadPidFile(ConsoleDir()).Pid == pid {
		RemovePidFile(ConsoleDir())
	}
}

// KillDaemon stops the daemon of one storage directory for good: its watcher is
// told to stay out of it first, then the server gets SIGTERM, up to 15s for a
// graceful exit, then SIGKILL.
func KillDaemon(dir string) error {
	watcher := readRecord(watchFilePath(dir))
	_ = os.Remove(watchFilePath(dir))
	// Read after the watcher lost its file: from here on the pid cannot change.
	if rec := ReadPidFile(dir); rec.Alive() {
		if err := sysproc.TermProcess(rec.Pid); err != nil && rec.Alive() {
			return err
		}
		rec.endWithin(15 * time.Second)
	}
	// It may have been starting the server just now. It then stops that server
	// before it exits.
	watcher.endWithin(5 * time.Second)
	if !ReadPidFile(dir).Alive() {
		RemovePidFile(dir)
	}
	return nil
}
