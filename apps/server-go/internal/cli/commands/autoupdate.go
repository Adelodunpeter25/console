// Auto-update: the daemon checks the rolling release on a heartbeat, stages
// whatever changed, and applies it once the server has been idle for a while.
//
// The restart is handed to a short-lived supervisor (the previous binary, which
// is known to work) so a build that installs fine but cannot serve is rolled
// back instead of leaving an unattended server down.
package commands

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

var (
	autoUpdateEvery      = 30 * time.Minute
	autoUpdateFirstCheck = 2 * time.Minute
	autoUpdateIdlePoll   = 15 * time.Second
	// autoUpdateIdleFor is how long the server must have been continuously
	// idle, so an update never lands in the gap between two turns.
	autoUpdateIdleFor = 2 * time.Minute
	// announceGrace gives connected clients time to receive the notice before
	// the daemon is stopped.
	announceGrace = 2 * time.Second

	badCommitFile = ".console-bad-commit"
)

// AutoUpdateOptions wires the updater to the running server.
type AutoUpdateOptions struct {
	// Busy reports work a restart would lose.
	Busy func() bool
	// Announce tells connected clients the server is about to restart.
	Announce func(commit string)
}

func autoUpdateDisabled() bool {
	switch strings.ToLower(strings.TrimSpace(os.Getenv("CONSOLE_AUTO_UPDATE"))) {
	case "0", "off", "false", "no", "disabled":
		return true
	}
	return false
}

// StartAutoUpdate runs the updater until the returned stop func is called. It
// does nothing for dev storage and for go-run builds, which are not installs.
func StartAutoUpdate(opts AutoUpdateOptions) func() {
	noop := func() {}
	if autoUpdateDisabled() {
		slog.Info("auto-update is off (CONSOLE_AUTO_UPDATE)")
		return noop
	}
	if daemon.ResolveMode() == daemon.ModeDev {
		return noop
	}
	exe, err := os.Executable()
	if err != nil || isGoBuildTemp(exe) {
		return noop
	}
	target, err := resolveUpgradeTarget()
	if err != nil {
		slog.Warn("auto-update unavailable", "error", err)
		return noop
	}
	if opts.Busy == nil {
		return noop
	}

	u := &updater{target: target, opts: opts}
	done := make(chan struct{})
	go func() {
		defer crashreport.Recover()
		timer := time.NewTimer(autoUpdateFirstCheck)
		defer timer.Stop()
		for {
			select {
			case <-done:
				return
			case <-timer.C:
				timer.Reset(u.step())
			}
		}
	}()
	return func() { close(done) }
}

type updater struct {
	target    upgradeTarget
	opts      AutoUpdateOptions
	staged    []stagedAsset
	stagedSHA string
	lastCheck time.Time
	idleSince time.Time
}

func (u *updater) drop() {
	discardStaged(u.staged)
	u.staged, u.stagedSHA = nil, ""
}

// step runs one heartbeat and returns how long to wait before the next.
func (u *updater) step() time.Duration {
	if _, err := os.Stat(pinPath(u.target)); err == nil {
		u.drop()
		return autoUpdateEvery
	}

	now := time.Now()
	if u.staged == nil || now.Sub(u.lastCheck) >= autoUpdateEvery {
		u.lastCheck = now
		if !u.refresh() {
			return autoUpdateEvery
		}
	}
	if u.staged == nil {
		return autoUpdateEvery
	}

	if u.opts.Busy() {
		u.idleSince = time.Time{}
		return autoUpdateIdlePoll
	}
	if u.idleSince.IsZero() {
		u.idleSince = now
	}
	if now.Sub(u.idleSince) < autoUpdateIdleFor {
		return autoUpdateIdlePoll
	}
	u.apply()
	return autoUpdateEvery
}

// refresh stages the published build when it is newer than the running one.
// It reports false when there is nothing to do or staging failed.
func (u *updater) refresh() bool {
	published := fetchPublishedCommit()
	current := ShortSHA(vcsSetting("vcs.revision"))
	if published == "" || current == "dev" || ShortSHA(published) == current || u.isBad(published) {
		u.drop()
		return false
	}
	if u.stagedSHA == published {
		return true
	}
	u.drop()
	staged, err := stageUpgrade(u.target, false)
	if err != nil {
		slog.Warn("auto-update download failed", "error", err)
		return false
	}
	if len(staged) == 0 {
		return false
	}
	if err := smokeTestStaged(staged, u.target.binPath); err != nil {
		slog.Warn("auto-update skipped a broken build", "commit", ShortSHA(published), "error", err)
		discardStaged(staged)
		u.markBad(published)
		return false
	}
	u.staged, u.stagedSHA = staged, published
	slog.Info("auto-update staged", "commit", ShortSHA(published), "files", len(staged))
	return true
}

func (u *updater) apply() {
	// Re-check: a prompt may have arrived since the last poll.
	if u.opts.Busy() {
		u.idleSince = time.Time{}
		return
	}
	bin := u.target.binPath
	prev := bin + ".prev"
	if err := copyExecutable(bin, prev, 0o755); err != nil {
		slog.Warn("auto-update cannot keep a rollback copy", "error", err)
		return
	}
	commit := u.stagedSHA
	if err := installStaged(u.staged); err != nil {
		slog.Warn("auto-update install failed", "error", err)
		u.drop()
		return
	}
	u.staged, u.stagedSHA = nil, ""

	slog.Info("auto-update restarting", "commit", ShortSHA(commit))
	if u.opts.Announce != nil {
		u.opts.Announce(ShortSHA(commit))
	}
	time.Sleep(announceGrace)

	supervisor := exec.Command(prev, "auto-restart", "--bin", bin, "--prev", prev, "--commit", commit)
	supervisor.Env = cliEnv()
	supervisor.SysProcAttr = detachedProcAttr()
	if logFile, err := daemon.OpenLogFile(); err == nil {
		defer logFile.Close()
		supervisor.Stdout, supervisor.Stderr = logFile, logFile
	}
	if err := supervisor.Start(); err != nil {
		slog.Error("auto-update could not start its supervisor; restoring the previous binary", "error", err)
		_ = copyExecutable(prev, bin, 0o755)
		return
	}
	_ = supervisor.Process.Release()
}

// cliEnv is the daemon's environment minus the switches that would make the
// binary start another server instead of acting as the CLI.
func cliEnv() []string {
	var env []string
	for _, kv := range os.Environ() {
		if !strings.HasPrefix(kv, "CONSOLE_SERVE=") && !strings.HasPrefix(kv, "CONSOLE_DAEMON=") {
			env = append(env, kv)
		}
	}
	return env
}

func (u *updater) badPath() string {
	return filepath.Join(filepath.Dir(u.target.binPath), badCommitFile)
}

// markBad remembers a commit that failed, so a bad build is not retried every
// 30 minutes. The next published commit gets a fresh attempt.
func (u *updater) markBad(commit string) { markBadCommit(u.target.binPath, commit) }

func markBadCommit(binPath, commit string) {
	_ = os.WriteFile(filepath.Join(filepath.Dir(binPath), badCommitFile), []byte(commit), 0o644)
}

func (u *updater) isBad(commit string) bool {
	data, err := os.ReadFile(u.badPath())
	return err == nil && strings.TrimSpace(string(data)) == commit
}

func copyExecutable(src, dest string, mode os.FileMode) error {
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	tmp := fmt.Sprintf("%s.new-%d", dest, os.Getpid())
	out, err := os.OpenFile(tmp, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, mode)
	if err != nil {
		return err
	}
	_, copyErr := io.Copy(out, in)
	if closeErr := out.Close(); copyErr == nil {
		copyErr = closeErr
	}
	if copyErr != nil {
		_ = os.Remove(tmp)
		return copyErr
	}
	return replaceFile(tmp, dest)
}

// SuperviseRestart restarts the daemon on the freshly installed binary and
// rolls back to prev when the new build does not come up and stay up. It runs
// from the previous binary, detached from the daemon it is replacing.
func SuperviseRestart(bin, prev, commit string) error {
	fmt.Printf("auto-update: restarting on %s\n", ShortSHA(commit))
	err := runCLI(bin, "restart")
	if err == nil {
		err = confirmHealthy()
	}
	if err == nil {
		fmt.Println("auto-update: new build is serving")
		return nil
	}

	fmt.Printf("auto-update: new build failed (%v); rolling back\n", err)
	markBadCommit(bin, commit)
	if st := daemon.GetStatus(); st.Running {
		_ = daemon.KillDaemon(st.Pid)
	}
	if err := copyExecutable(prev, bin, 0o755); err != nil {
		return fmt.Errorf("rollback failed: %w", err)
	}
	return runCLI(bin, "start")
}

func runCLI(bin string, args ...string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, bin, args...)
	cmd.Env = cliEnv()
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	return cmd.Run()
}

// confirmHealthy waits for /health, then checks the daemon is still alive a
// few seconds later: a build that crashes after binding is caught here, not
// by the start command.
func confirmHealthy() error {
	cfg := daemon.LoadConfig(daemon.ConsoleDir())
	host := cfg.Host
	switch host {
	case "", "0.0.0.0", "::", "[::]":
		host = "127.0.0.1"
	}
	url := "http://" + net.JoinHostPort(host, cfg.Port) + "/health"
	client := &http.Client{Timeout: time.Second}
	healthy := func() bool {
		resp, err := client.Get(url)
		if err != nil {
			return false
		}
		resp.Body.Close()
		return resp.StatusCode == http.StatusOK
	}

	deadline := time.Now().Add(30 * time.Second)
	for !healthy() {
		if time.Now().After(deadline) {
			return fmt.Errorf("no healthy answer within 30s")
		}
		time.Sleep(time.Second)
	}
	time.Sleep(10 * time.Second)
	if !daemon.GetStatus().Running || !healthy() {
		return fmt.Errorf("daemon stopped serving after start")
	}
	return nil
}
