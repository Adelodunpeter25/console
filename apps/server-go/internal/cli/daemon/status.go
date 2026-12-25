// Daemon status: running/pid/uptime/port/host/mode, including the
// dual-directory fallback so stop/status work regardless of which storage mode
// the running daemon used.
package daemon

import (
	"fmt"
	"time"
)

type Status struct {
	Running bool
	// Restarting means the server crashed and its watcher is about to start it
	// again. Running is false meanwhile.
	Restarting bool
	Pid        int
	// Uptime is the running daemon's age, empty when it cannot be measured.
	Uptime string
	Port   string
	Host   string
	Mode   Mode
	// Dir is the storage directory the running daemon uses. Callers that
	// write to the server's data — minting a pairing grant, for one — must
	// use this directory and not the current mode's, or they would write to
	// a server that is not the one running.
	Dir string
}

// GetStatus checks ConsoleDir first, then AlternateConsoleDir, clearing any
// stale PID file it finds along the way.
//
// A PID file only counts when the process it names is still the process that
// wrote it: a bare pid outlives a reboot and is then reused, so trusting one
// would mean reporting a stranger as the daemon and signalling it on stop.
// The file of a crashed server stays while its watcher waits to restart it.
func GetStatus() Status {
	waiting := Status{}
	for _, dir := range []string{ConsoleDir(), AlternateConsoleDir()} {
		rec := ReadPidFile(dir)
		if rec.Alive() {
			return buildRunningStatus(rec, dir)
		}
		if rec.Pid == 0 {
			continue
		}
		if !readRecord(watchFilePath(dir)).Alive() {
			RemovePidFile(dir)
			continue
		}
		if waiting.Dir == "" {
			waiting = buildRunningStatus(Record{}, dir)
			waiting.Running, waiting.Restarting = false, true
		}
	}
	return waiting
}

func buildRunningStatus(rec Record, dir string) Status {
	uptime := ""
	if d, ok := rec.Uptime(); ok {
		uptime = formatUptime(d)
	}

	mode := ModeProduction
	if dir == ConsoleDir() {
		mode = ResolveMode()
	} else {
		mode = alternateMode()
	}
	cfg := LoadConfig(dir)
	return Status{
		Running: true, Pid: rec.Pid, Uptime: uptime,
		Port: cfg.Port, Host: cfg.Host, Mode: mode, Dir: dir,
	}
}

// formatUptime renders an age as ps-style elapsed time, D-HH:MM:SS above a
// day and HH:MM:SS below it.
func formatUptime(d time.Duration) string {
	if d < 0 {
		d = 0
	}
	clock := d.Truncate(time.Second).String()
	if days := int64(d / (24 * time.Hour)); days > 0 {
		rest := d - time.Duration(days)*24*time.Hour
		return fmt.Sprintf("%d-%s", days, rest.Truncate(time.Second))
	}
	return clock
}
