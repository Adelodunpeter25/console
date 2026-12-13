//go:build windows

package sysproc

import "os"

var quitSignals = []os.Signal{os.Interrupt}

func ignoreBrokenPipe() {}
