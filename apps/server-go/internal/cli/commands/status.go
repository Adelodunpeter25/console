// Status command - check daemon status.
package commands

import (
	"errors"
	"fmt"
	"os"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
)

// ErrNotRunning reports that no daemon is running, so a caller that asked a
// question only a running daemon can answer can tell that apart from a
// failure.
var ErrNotRunning = errors.New("daemon is not running")

// StatusOptions configures what a status read is allowed to do.
type StatusOptions struct {
	// URL prints only the copy-pasteable pairing URL, one line, with no
	// prose — the form a script or a clipboard consumes.
	URL bool
	// Quiet suppresses all output, leaving only the exit status — the form a
	// health probe or an init script wants.
	Quiet bool
	// Pair adds the full pairing block (code, URL and QR) to the report.
	// It is opt-in because minting a grant is a write: a plain status read
	// must stay read-only so it works on a full disk, a read-only mount, or
	// while the daemon holds the database write lock.
	Pair bool
}

// StatusDaemon prints whether the daemon is running, and how to pair a
// device with it when explicitly asked.
func StatusDaemon(options StatusOptions) error {
	status := daemon.GetStatus()
	if options.Quiet {
		if !status.Running {
			return ErrNotRunning
		}
		return nil
	}
	if !status.Running {
		// A caller asking for the URL gets nothing on stdout and a reason on
		// stderr, so a shell capturing the output gets an empty string
		// rather than the English sentence.
		if options.URL {
			fmt.Fprintln(os.Stderr, "Daemon is not running")
			return ErrNotRunning
		}
		fmt.Println("Daemon is not running")
		fmt.Println("Run 'console start' to start the daemon")
		return nil
	}

	if options.URL {
		return PrintPairingURL(status.Dir)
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
	printPortLinks(status.Dir)
	if version := BuildVersion(); version != "" {
		fmt.Printf("Version: %s\n", version)
	}
	// A plain status read is read-only: the pairing block mints a grant,
	// which is a database write, so it only appears when asked for. That
	// keeps status working on a read-only filesystem and off the daemon's
	// write lock. 'console pair' is the usual way to get one.
	if options.Pair {
		PrintPairing(status.Dir)
	} else {
		fmt.Println("Run 'console status --url' for a pairing URL, or 'console pair' for a code and QR.")
	}
	return nil
}
