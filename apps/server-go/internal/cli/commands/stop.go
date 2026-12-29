package commands

import (
	"fmt"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
)

// StopOptions configures stop.
type StopOptions struct {
	// Quiet suppresses output, leaving only the exit status.
	Quiet bool
}

// StopDaemon stops the running daemon.
//
// "Already stopped" is success: the caller asked for a state, and that state
// holds. Only a daemon that refuses to die is an error, so a script that runs
// stop before start cannot fail on a machine where the daemon had already
// exited.
func StopDaemon(options StopOptions) error {
	status := daemon.GetStatus()
	if status.Restarting {
		if err := daemon.KillDaemon(status.Dir); err != nil {
			return fmt.Errorf("stop daemon: %w", err)
		}
		if !options.Quiet {
			fmt.Println("Daemon had crashed and was about to restart. It stays stopped now.")
		}
		return nil
	}
	if !status.Running {
		if !options.Quiet {
			fmt.Println("Daemon is not running")
		}
		return nil
	}

	if !options.Quiet {
		fmt.Printf("Stopping daemon (PID: %d)...\n", status.Pid)
	}
	if err := daemon.KillDaemon(status.Dir); err != nil {
		return fmt.Errorf("stop daemon %d: %w", status.Pid, err)
	}
	if !options.Quiet {
		fmt.Println("Daemon stopped successfully")
	}
	return nil
}
