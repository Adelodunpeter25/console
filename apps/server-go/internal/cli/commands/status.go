// Status command - check daemon status.
package commands

import (
	"errors"
	"fmt"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
)

// ErrNotRunning reports that no daemon is running, so a caller that asked a
// question only a running daemon can answer can tell that apart from a
// failure.
var ErrNotRunning = errors.New("daemon is not running")

// StatusOptions configures what a status read is allowed to do.
type StatusOptions struct {
	// Quiet suppresses all output, leaving only the exit status — the form a
	// health probe or an init script wants.
	Quiet bool
}

// StatusDaemon prints whether the daemon is running. It only reads, so it works
// while the daemon holds the database write lock.
func StatusDaemon(options StatusOptions) error {
	status := daemon.GetStatus()
	if options.Quiet {
		if !status.Running {
			return ErrNotRunning
		}
		return nil
	}
	if status.Restarting {
		fmt.Println("Daemon crashed and is about to restart by itself")
		fmt.Println("Run 'console logs' to see why, or 'console stop' to keep it stopped")
		return nil
	}
	if !status.Running {
		fmt.Println("Daemon is not running")
		fmt.Println("Run 'console start' to start the daemon")
		return nil
	}

	fmt.Println("Daemon is running")
	fmt.Printf("PID: %d\n", status.Pid)
	uptime := status.Uptime
	if uptime == "" {
		uptime = "unknown"
	}
	fmt.Printf("Uptime: %s\n", uptime)
	// The address a client should use, not the bind address: a wildcard
	// bind or a tunnel means the two differ.
	fmt.Printf("Server: %s\n", publicBaseURL(status.Dir))
	if version := BuildVersion(); version != "" {
		fmt.Printf("Version: %s\n", version)
	}
	printLoginHint(status.Dir)
	return nil
}
