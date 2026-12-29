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
	"sync/atomic"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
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

// Update states reported to clients.
const (
	UpdateDisabled  = "disabled"
	UpdateUnknown   = "unknown"
	UpdateUpToDate  = "up_to_date"
	UpdateAvailable = "available"
	UpdatePending   = "updating"
	UpdateFailed    = "failed"
)

// UpdateStatus is what a client is told about this server's build.
type UpdateStatus struct {
	State   string `json:"state"`
	Current string `json:"current"`
	Latest  string `json:"latest"`
}

// AutoUpdater is the running updater. A nil one reports updates as disabled.
type AutoUpdater struct {
	u         *updater
	done      chan struct{}
	now       chan struct{}
	requested atomic.Value // commit a client asked for
}

// StartAutoUpdate runs the updater until Stop. It returns nil when updates are
// off, and for dev storage and go-run builds, which are not installs.
func StartAutoUpdate(opts AutoUpdateOptions) *AutoUpdater {
	if autoUpdateDisabled() {
		slog.Info("auto-update is off (CONSOLE_AUTO_UPDATE)")
		return nil
	}
	if daemon.ResolveMode() == daemon.ModeDev {
		return nil
	}
	exe, err := os.Executable()
	if err != nil || isGoBuildTemp(exe) {
		return nil
	}
	target, err := resolveUpgradeTarget()
	if err != nil {
		slog.Warn("auto-update unavailable", "error", err)
		return nil
	}
	if opts.Busy == nil {
		return nil
	}

	a := &AutoUpdater{u: &updater{target: target, opts: opts}, done: make(chan struct{}), now: make(chan struct{}, 1)}
	go func() {
		defer crashreport.Recover()
		timer := time.NewTimer(autoUpdateFirstCheck)
		defer timer.Stop()
		for {
			select {
			case <-a.done:
				return
			case <-a.now:
				a.u.lastCheck = time.Time{}
			case <-timer.C:
			}
			next := a.u.step()
			// Nothing staged means a download or install failed: offer it again.
			if a.u.staged == nil {
				a.requested.Store("")
			}
			timer.Reset(next)
		}
	}()
	return a
}

// Stop ends the updater loop.
func (a *AutoUpdater) Stop() {
	if a != nil {
		close(a.done)
	}
}

// Status compares this build with the published one.
func (a *AutoUpdater) Status() UpdateStatus {
	status := UpdateStatus{State: UpdateDisabled, Current: ShortSHA(vcsSetting("vcs.revision"))}
	if a == nil {
		return status
	}
	if _, err := os.Stat(pinPath(a.u.target)); err == nil {
		return status
	}
	published := fetchPublishedCommit()
	status.Latest = ShortSHA(published)
	switch {
	case published == "" || status.Current == "dev":
		status.State = UpdateUnknown
	case status.Latest == status.Current:
		status.State = UpdateUpToDate
	case a.u.isBad(published):
		status.State = UpdateFailed
	case a.requested.Load() == published:
		status.State = UpdatePending
	default:
		status.State = UpdateAvailable
	}
	return status
}

// Update checks now instead of at the next interval. The restart still waits
// for the server to be idle.
func (a *AutoUpdater) Update() UpdateStatus {
	status := a.Status()
	if status.State != UpdateAvailable && status.State != UpdatePending {
		return status
	}
	a.requested.Store(fetchPublishedCommit())
	select {
	case a.now <- struct{}{}:
	default:
	}
	status.State = UpdatePending
	return status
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
	return utils.WithoutDaemonEnv(os.Environ())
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
	if st := daemon.GetStatus(); st.Running || st.Restarting {
		_ = daemon.KillDaemon(st.Dir)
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
