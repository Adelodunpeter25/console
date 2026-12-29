// Watcher ownership: which process restarts the server after a crash.
//
// The file is also the off switch. A watcher only restarts the server while the
// file still names it, so removing the file is how stop, restart and an update
// say "this exit is wanted". That works the same on Windows, where a stopped
// server cannot be told from a crashed one by its exit code.
package daemon

import (
	"fmt"
	"os"
	"path/filepath"
	"time"
)

const claimSettle = 200 * time.Millisecond

func watchFilePath(dir string) string {
	return filepath.Join(dir, "daemon.watch")
}

// ClaimWatch makes this process the watcher of the active storage directory.
func ClaimWatch() error {
	if err := EnsureConsoleDir(); err != nil {
		return err
	}
	path := watchFilePath(ConsoleDir())
	f, err := os.OpenFile(path, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o644)
	leftOver := os.IsExist(err)
	if leftOver {
		// Its owner may have created it a moment ago and not filled it in yet.
		time.Sleep(claimSettle)
		if rec := readRecord(path); rec.Alive() {
			return fmt.Errorf("another start is in progress (PID: %d)", rec.Pid)
		}
		_ = os.Remove(path)
		f, err = os.OpenFile(path, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o644)
	}
	if err != nil {
		return err
	}
	_, err = f.WriteString(newRecord(os.Getpid()).String())
	if closeErr := f.Close(); err == nil {
		err = closeErr
	}
	if err != nil {
		return err
	}
	if leftOver {
		// Another start may have seen the same leftover and removed this file.
		time.Sleep(claimSettle)
		if !OwnsWatch() {
			return fmt.Errorf("another start is in progress")
		}
	}
	return nil
}

// OwnsWatch reports whether this process is still the watcher.
func OwnsWatch() bool {
	return readRecord(watchFilePath(ConsoleDir())).Pid == os.Getpid()
}

// ReleaseWatch gives the role up, unless another process already has it.
func ReleaseWatch() {
	if OwnsWatch() {
		_ = os.Remove(watchFilePath(ConsoleDir()))
	}
}
