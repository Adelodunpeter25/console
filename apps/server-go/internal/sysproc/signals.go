package sysproc

import (
	"os"
	"os/signal"
)

// NotifySignals registers ch for the termination signals the platform
// delivers: SIGINT everywhere, plus SIGTERM where it exists (Unix). On
// Windows there is no SIGTERM delivery to a console process, so only
// Ctrl+C (SIGINT) arrives; `console stop` terminates the daemon directly.
func NotifySignals(ch chan<- os.Signal) {
	signal.Notify(ch, quitSignals...)
}

// IgnoreBrokenPipe keeps a dead log pipe from killing the process. Unix
// raises SIGPIPE on EPIPE writes; Windows has no SIGPIPE, so this is a
// no-op there (see signals_windows.go).
func IgnoreBrokenPipe() { ignoreBrokenPipe() }
