// Crash restart: `console start` runs the server under a small watcher that
// starts it again when it dies without being asked to.
package commands

import (
	"fmt"
	"log/slog"
	"os"
	"os/exec"
	"runtime/debug"
	"strconv"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// WatchCommand is the hidden subcommand `console start` runs detached.
const WatchCommand = "watch"

var (
	// restartDelays is the wait before each restart in a row. A crash after
	// the last one ends the restarts.
	restartDelays = []time.Duration{
		time.Second, 2 * time.Second, 4 * time.Second,
		8 * time.Second, 16 * time.Second, 32 * time.Second,
	}
	// stableAfter is how long the server must run for earlier crashes to stop
	// counting.
	stableAfter = 5 * time.Minute
	// freshStart is longer than an update's supervisor watches a new build
	// (confirmHealthy). A server that crashes sooner stays down that long too,
	// so the supervisor sees the failure and rolls back.
	freshStart = 20 * time.Second
)

// WatchDaemon runs the server and restarts it after a crash, on the same port
// and settings. It returns once the server was stopped on purpose, when the
// first start fails, or when the server keeps crashing.
func WatchDaemon() error {
	launch, err := resolveServerLaunch()
	if err != nil {
		return err
	}
	if err := daemon.ClaimWatch(); err != nil {
		return err
	}
	defer daemon.ReleaseWatch()

	crashes, pid := 0, 0
	// Left in place between a crash and the restart: see daemon.GetStatus.
	defer func() { daemon.RemovePidFileOf(pid) }()
	for first := true; ; first = false {
		started := time.Now()
		child, runErr := spawnServer(launch)
		if first && runErr != nil {
			return runErr
		}
		if runErr == nil {
			pid = child.Process.Pid
			// Stopped, or replaced by another start, while this one was spawning.
			if !daemon.OwnsWatch() {
				_ = sysproc.TermProcess(pid)
			}
			exited := make(chan error, 1)
			go func() { exited <- child.Wait() }()
			if first {
				if err := waitHealthy(os.Getenv("HOST"), os.Getenv("PORT"), pid, exited); err != nil {
					return fmt.Errorf("server did not start: %w", err)
				}
			}
			// This process now sleeps for as long as the server runs.
			debug.FreeOSMemory()
			runErr = <-exited
			if runErr == nil {
				return nil
			}
		}
		if !daemon.OwnsWatch() {
			return nil
		}

		crashedAt, ran := time.Now(), time.Since(started)
		if ran >= stableAfter {
			crashes = 0
		}
		crashes++
		if crashes > len(restartDelays) {
			logWatch("server keeps crashing, giving up; run 'console start' to try again",
				"reason", runErr.Error(), "crashes", crashes)
			return nil
		}
		delay := restartDelays[crashes-1]
		if first && ran < freshStart {
			delay = freshStart
		}
		logWatch("server crashed, restarting it", "reason", runErr.Error(),
			"ran", ran.Round(time.Second).String(), "in", delay.String(), "crashes", crashes)
		for time.Since(crashedAt) < delay {
			time.Sleep(100 * time.Millisecond)
			if !daemon.OwnsWatch() {
				return nil
			}
		}
		// Started meanwhile by a build that predates the watcher.
		if daemon.ReadPidFile(daemon.ConsoleDir()).Alive() {
			return nil
		}
		_ = os.Setenv(utils.CrashedAtEnv, strconv.FormatInt(crashedAt.UnixMilli(), 10))
	}
}

// spawnServer starts the server on the current log file and records its pid.
func spawnServer(launch serverLaunch) (*exec.Cmd, error) {
	logFile, err := daemon.OpenLogFile()
	if err != nil {
		return nil, fmt.Errorf("open log file: %w", err)
	}
	defer logFile.Close()
	child := exec.Command(launch.cmd, launch.args...)
	child.Stdout, child.Stderr = logFile, logFile
	child.SysProcAttr = detachedProcAttr()
	if err := child.Start(); err != nil {
		return nil, err
	}
	if err := daemon.WritePidFile(child.Process.Pid); err != nil {
		_ = child.Process.Kill()
		_ = child.Wait()
		return nil, fmt.Errorf("write pid file: %w", err)
	}
	return child, nil
}

// logWatch writes one line to the daemon log as it is now, since the log may
// have been rolled over after this process started.
func logWatch(msg string, args ...any) {
	f, err := daemon.OpenLogFile()
	if err != nil {
		return
	}
	defer f.Close()
	slog.New(slog.NewJSONHandler(f, nil)).Error(msg, args...)
}
