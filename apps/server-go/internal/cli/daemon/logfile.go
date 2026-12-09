// Daemon log file lifecycle: open for append, roll it over, and expire old logs.
package daemon

import (
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

const (
	// logRotateBytes is how large the daemon log may grow before it is
	// rolled. A write-heavy day is a few MB, so 32 MB keeps a useful history
	// without letting one runaway log fill a disk.
	logRotateBytes int64 = 32 << 20
	// logKeepRotated is how many rolled files are kept (daemon.log.1 … .N).
	logKeepRotated = 3
	// logRetention is how long a log may stay before it is expired.
	logRetention = 30 * 24 * time.Hour
)

// OpenLogFile opens the daemon log for append, rotating first when it has
// grown past logRotateBytes or is older than logRetention. Rolling here rather
// than inside the writer keeps it to one check per daemon start; the server
// prunes aged logs on a timer while it stays alive.
func OpenLogFile() (*os.File, error) {
	if err := EnsureConsoleDir(); err != nil {
		return nil, err
	}
	path := LogFilePath()
	now := time.Now()
	if fi, err := os.Stat(path); err == nil && (fi.Size() >= logRotateBytes || fi.ModTime().Before(now.Add(-logRetention))) {
		rotateLogFile(path)
	}
	PruneOldLogs(now)
	return os.OpenFile(path, os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o644)
}

// PruneOldLogs deletes rotated daemon logs whose modification time is older
// than 30 days. The active log is left alone: the daemon's stdout is still
// attached to it. Missing directories and unrelated files are ignored.
func PruneOldLogs(now time.Time) {
	dir := LogsDir()
	entries, err := os.ReadDir(dir)
	if err != nil {
		return
	}
	cutoff := now.Add(-logRetention)
	for _, entry := range entries {
		suffix, ok := strings.CutPrefix(entry.Name(), "daemon.log.")
		if !ok || entry.IsDir() {
			continue
		}
		n, err := strconv.Atoi(suffix)
		if err != nil || n < 1 || n > logKeepRotated {
			continue
		}
		info, err := entry.Info()
		if err != nil || !info.ModTime().Before(cutoff) {
			continue
		}
		path := filepath.Join(dir, entry.Name())
		if err := os.Remove(path); err != nil {
			continue
		}
		slog.Info("removed expired daemon log", "path", path, "age", now.Sub(info.ModTime()))
	}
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
