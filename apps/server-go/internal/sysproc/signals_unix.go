//go:build !windows

package sysproc

import (
	"os"
	"os/signal"
	"syscall"
)

var quitSignals = []os.Signal{os.Interrupt, syscall.SIGTERM}

func ignoreBrokenPipe() { signal.Ignore(syscall.SIGPIPE) }
