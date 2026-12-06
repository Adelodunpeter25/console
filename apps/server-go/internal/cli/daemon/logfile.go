// Daemon log file lifecycle: open for append, and roll it over before it
// grows without a bound.
package daemon

import (
	"fmt"
	"os"
)

const (
	// logRotateBytes is how large the daemon log may grow before it is
	// rolled. A write-heavy day is a few MB, so 32 MB keeps a useful history
	// without letting one runaway log fill a disk.
	logRotateBytes int64 = 32 << 20
	// logKeepRotated is how many rolled files are kept (daemon.log.1 … .N).
	logKeepRotated = 3
)

// OpenLogFile opens the daemon log for append, rotating first when it has
// grown past logRotateBytes. Rolling here rather than inside the writer keeps
// it to one check per daemon start: a server that runs for weeks without a
// restart is not the case this is protecting against, and the CLI can trim a
// log on demand via TrimLogFile.
func OpenLogFile() (*os.File, error) {
	if err := EnsureConsoleDir(); err != nil {
		return nil, err
	}
	path := LogFilePath()
	if fi, err := os.Stat(path); err == nil && fi.Size() >= logRotateBytes {
		rotateLogFile(path)
	}
	return os.OpenFile(path, os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o644)
}

// rotateLogFile shifts daemon.log → .1 → .2 → .3, dropping the oldest.
// A failure here is not worth failing a start over: the log stays large,
// which is untidy rather than broken.
func rotateLogFile(path string) {
	for i := logKeepRotated - 1; i >= 1; i-- {
		_ = os.Rename(fmt.Sprintf("%s.%d", path, i), fmt.Sprintf("%s.%d", path, i+1))
	}
	_ = os.Rename(path, path+".1")
}

// TrimLogFile rolls the daemon log immediately, for `console logs --trim`.
func TrimLogFile() error {
	if err := EnsureConsoleDir(); err != nil {
		return err
	}
	rotateLogFile(LogFilePath())
	return nil
}
