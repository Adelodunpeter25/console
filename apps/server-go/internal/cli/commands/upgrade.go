// Upgrade command - re-download of the latest `console` binary.
//
// There are no version tags: every push to main rebuilds the rolling release
// and the newest build wins. The commit the release was built from is
// published beside the binary, so "is there anything new?" is answered by
// comparing that against this build's own commit instead of downloading
// something already identical.
//
// The check is advisory. An unstamped build (go run, a local dev binary, a
// release predating the stamp) cannot prove it is current, so it upgrades.
package commands

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// upgradeURL is where assets are fetched from: the override when set, so a
// mirror (or a test) can serve them, and the public release otherwise.
func upgradeURL(asset string) string {
	base := strings.TrimRight(upgradeBase, "/")
	if base == "" {
		base = upgradeBaseURL
	}
	return base + "/" + asset
}

// fetchPublishedCommit reads the commit this platform's published binary was
// built from, or "" when the release does not say. A platform whose build
// failed keeps its older binary, so each has its own stamp; the shared one
// covers releases that predate that. Best-effort by design: a missing stamp
// must never block an upgrade.
func fetchPublishedCommit() string {
	if target, err := resolveUpgradeTarget(); err == nil {
		if commit := fetchCommitAsset("console-server-" + target.suffix + ".commit"); commit != "" {
			return commit
		}
	}
	return fetchCommitAsset("console-server.commit")
}

func fetchCommitAsset(name string) string {
	resp, err := upgradeClient.Get(upgradeURL(name)) //nolint:gosec // fixed release URL
	if err != nil {
		return ""
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return ""
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, 256))
	if err != nil {
		return ""
	}
	// The asset holds a full sha; the refusal to shorten it lives in
	// ShortSHA, so store both sides at the same width here.
	return strings.TrimSpace(string(body))
}

// upgradeClient bounds a download. The zero-value client waits forever on a
// stalled connection, which is how `console upgrade` would hang with no
// explanation.
var upgradeClient = &http.Client{Timeout: 10 * time.Minute}

// downloadAttempts is how many times a failed asset download is retried. The
// release assets sit behind a CDN that occasionally drops a connection
// mid-body; one retry turns that from a failed upgrade into a slow one.
const downloadAttempts = 3

const (
	upgradeRepo    = "Adelodunpeter25/console"
	upgradeBaseURL = "https://github.com/" + upgradeRepo + "/releases/download/console-server"
)

// upgradeBase lets a test or an air-gapped mirror point the whole upgrade at
// another host. Empty means the public release URL.
var upgradeBase = os.Getenv("CONSOLE_UPGRADE_BASE")

// upgradeTarget is where the new binary and fff sidecar land.
type upgradeTarget struct {
	suffix   string
	binPath  string
	binAsset string
	libPath  string
	libAsset string
	cuaPath  string
	cuaAsset string
	// libvoxl is dlopened at runtime (best-effort). Empty on Windows, which has no build.
	voxlPath  string
	voxlAsset string
	// libtinyasr is dlopened at runtime (best-effort). Empty on Windows, which has no build yet.
	tinyasrPath  string
	tinyasrAsset string
	// boxPath is the tiny Landlock box-exec helper (Linux only; empty elsewhere, where confinement needs no re-exec). Best-effort: without it the server re-execs itself per boxed command.
	boxPath  string
	boxAsset string
}

func resolveUpgradeTarget() (upgradeTarget, error) {
	var osName string
	switch runtime.GOOS {
	case "darwin":
		osName = "macos"
	case "linux":
		osName = "linux"
	case "windows":
		osName = "windows"
	default:
		return upgradeTarget{}, fmt.Errorf("unsupported OS: %s (only Linux, macOS, and Windows are supported)", runtime.GOOS)
	}
	var arch string
	switch runtime.GOARCH {
	case "arm64":
		arch = "arm64"
	case "amd64":
		arch = "x64"
	default:
		return upgradeTarget{}, fmt.Errorf("unsupported architecture: %s (only x64 and arm64 are supported)", runtime.GOARCH)
	}

	suffix := osName + "-" + arch
	// The release asset carries .exe on Windows; the installed file must
	// too, or Windows refuses to execute it.
	ext := ""
	if osName == "windows" {
		ext = ".exe"
	}
	binAsset := "console-" + suffix + ext
	binName := "console" + ext
	libAsset := "libfff_c-" + suffix + ".so"
	libFile := "libfff_c.so"
	// The cua driver's file name differs on Windows (no lib prefix), matching
	// the loader's per-GOOS libraryNames().
	cuaAsset := "libcua_driver_sdk-" + suffix + ".so"
	cuaFile := "libcua_driver_sdk.so"
	switch osName {
	case "windows":
		libAsset = "libfff_c-" + suffix + ".dll"
		libFile = "libfff_c.dll"
		cuaAsset = "cua_driver_sdk-" + suffix + ".dll"
		cuaFile = "cua_driver_sdk.dll"
	case "macos":
		libAsset = "libfff_c-" + suffix + ".dylib"
		libFile = "libfff_c.dylib"
		cuaAsset = "libcua_driver_sdk-" + suffix + ".dylib"
		cuaFile = "libcua_driver_sdk.dylib"
	}

	voxlAsset, voxlFile := "", ""
	switch osName {
	case "linux":
		voxlAsset, voxlFile = "libvoxl-"+suffix+".so", "libvoxl.so"
	case "macos":
		voxlAsset, voxlFile = "libvoxl-"+suffix+".dylib", "libvoxl.dylib"
	}
	tinyasrAsset, tinyasrFile := "", ""
	switch osName {
	case "linux":
		tinyasrAsset, tinyasrFile = "libtinyasr-"+suffix+".so", "libtinyasr.so"
	case "macos":
		tinyasrAsset, tinyasrFile = "libtinyasr-"+suffix+".dylib", "libtinyasr.dylib"
	}
	boxAsset, boxFile := "", ""
	if osName == "linux" {
		boxAsset, boxFile = "console-box-exec-"+suffix, "console-box-exec"
	}
	boxAt := func(dir string) string {
		if boxFile == "" {
			return ""
		}
		return filepath.Join(dir, boxFile)
	}

	voxlAt := func(dir string) string {
		if voxlFile == "" {
			return ""
		}
		return filepath.Join(dir, voxlFile)
	}

	tinyasrAt := func(dir string) string {
		if tinyasrFile == "" {
			return ""
		}
		return filepath.Join(dir, tinyasrFile)
	}

	// A Go binary is always compiled, so the binary swaps itself in place —
	// unless running under `go run` (temp exe), where we target the install
	// dir (overridable via CONSOLE_INSTALL_DIR).
	if exe, err := os.Executable(); err == nil && !isGoBuildTemp(exe) {
		dir := filepath.Dir(exe)
		return upgradeTarget{
			suffix: suffix, binPath: exe, binAsset: binAsset,
			libPath: filepath.Join(dir, libFile), libAsset: libAsset,
			cuaPath: filepath.Join(dir, cuaFile), cuaAsset: cuaAsset,
			voxlPath: voxlAt(dir), voxlAsset: voxlAsset,
			tinyasrPath: tinyasrAt(dir), tinyasrAsset: tinyasrAsset,
			boxPath: boxAt(dir), boxAsset: boxAsset,
		}, nil
	}
	prefix := os.Getenv("CONSOLE_INSTALL_DIR")
	if prefix == "" {
		if runtime.GOOS == "windows" {
			// Matches install.ps1 / install.sh (Windows): %LOCALAPPDATA%\Console\bin.
			if base := os.Getenv("LOCALAPPDATA"); base != "" {
				prefix = filepath.Join(base, "Console", "bin")
			} else {
				home, _ := os.UserHomeDir()
				prefix = filepath.Join(home, "AppData", "Local", "Console", "bin")
			}
		} else {
			home, _ := os.UserHomeDir()
			prefix = filepath.Join(home, ".local", "bin")
		}
	}
	return upgradeTarget{
		suffix: suffix, binPath: filepath.Join(prefix, binName), binAsset: binAsset,
		libPath: filepath.Join(prefix, libFile), libAsset: libAsset,
		cuaPath: filepath.Join(prefix, cuaFile), cuaAsset: cuaAsset,
		voxlPath: voxlAt(prefix), voxlAsset: voxlAsset,
		tinyasrPath: tinyasrAt(prefix), tinyasrAsset: tinyasrAsset,
		boxPath: boxAt(prefix), boxAsset: boxAsset,
	}, nil
}

// isGoBuildTemp reports whether exe is a `go run`/`go test` temp binary
// (never a real install target).
func isGoBuildTemp(exe string) bool {
	return strings.Contains(exe, string(filepath.Separator)+"go-build") ||
		strings.HasSuffix(exe, ".test") ||
		strings.Contains(exe, string(filepath.Separator)+"Temp"+string(filepath.Separator))
}

// manifestAsset lists the SHA-256 of every published file. It lets an upgrade
// skip files it already has (the native libraries change rarely, the binary on
// every push) and refuse a download that arrived damaged.
var manifestAsset = "console-server.sha256"

// pinFile marks an install whose binary was built locally (make install).
// Auto-update leaves a pinned install alone; `console upgrade` lifts the pin.
var pinFile = ".console-pinned"

func pinPath(t upgradeTarget) string { return filepath.Join(filepath.Dir(t.binPath), pinFile) }

// fetchManifest maps asset name to its published SHA-256. Best-effort: a
// release without a manifest yields an empty map, and every file is then
// downloaded unverified.
func fetchManifest() map[string]string {
	sums := map[string]string{}
	resp, err := upgradeClient.Get(upgradeURL(manifestAsset)) //nolint:gosec // fixed release URL
	if err != nil {
		return sums
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return sums
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, 64<<10))
	if err != nil {
		return sums
	}
	for _, line := range strings.Split(string(body), "\n") {
		if fields := strings.Fields(line); len(fields) == 2 {
			sums[strings.TrimPrefix(fields[1], "*")] = strings.ToLower(fields[0])
		}
	}
	return sums
}

func sha256File(path string) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	h := sha256.New()
	if _, err := io.Copy(h, f); err != nil {
		return "", err
	}
	return hex.EncodeToString(h.Sum(nil)), nil
}

// asset is one release file and where it is installed.
type asset struct {
	name     string
	dest     string
	mode     os.FileMode
	required bool
	note     string
}

// assets lists what an install consists of. The binary is last so it is
// never swapped in ahead of the libraries it loads.
func (t upgradeTarget) assets() []asset {
	list := []asset{
		{t.libAsset, t.libPath, 0o644, true, ""},
		{t.cuaAsset, t.cuaPath, 0o644, false, "computer-use will be unavailable"},
	}
	if t.voxlPath != "" {
		list = append(list, asset{t.voxlAsset, t.voxlPath, 0o644, false, "Computer tab may be unavailable"})
	}
	if t.tinyasrPath != "" {
		list = append(list, asset{t.tinyasrAsset, t.tinyasrPath, 0o644, false, "local speech-to-text will be unavailable"})
	}
	if t.boxPath != "" {
		list = append(list, asset{t.boxAsset, t.boxPath, 0o755, false, "boxed commands will be slower"})
	}
	return append(list, asset{t.binAsset, t.binPath, 0o755, true, ""})
}

// stagedAsset is a downloaded, verified file waiting beside its destination.
type stagedAsset struct {
	asset
	tmp string
}

// stageUpgrade downloads every file whose installed copy differs from the
// manifest into a temporary file beside its destination. Nothing is
// installed, so a failure leaves the current install untouched. force
// re-downloads files that already match.
func stageUpgrade(target upgradeTarget, force bool) ([]stagedAsset, error) {
	sums := fetchManifest()
	assets := target.assets()
	tmps := make([]string, len(assets))
	errs := make([]error, len(assets))

	// The files are independent, so they download in parallel: serially one
	// slow CDN response multiplies the wait.
	var wg sync.WaitGroup
	for i, a := range assets {
		wg.Add(1)
		go func(i int, a asset) {
			defer wg.Done()
			sum := sums[a.name]
			if sum != "" && !force {
				if local, err := sha256File(a.dest); err == nil && local == sum {
					return
				}
			}
			tmps[i], errs[i] = downloadTo(upgradeURL(a.name), a.dest, a.mode, sum)
		}(i, a)
	}
	wg.Wait()

	var staged []stagedAsset
	var failed error
	for i, a := range assets {
		switch {
		case errs[i] == nil:
			if tmps[i] != "" {
				staged = append(staged, stagedAsset{a, tmps[i]})
			}
		case a.required:
			if failed == nil {
				failed = errs[i]
			}
		default:
			fmt.Printf("NOTE: %s not updated (%v); %s.\n", filepath.Base(a.dest), errs[i], a.note)
		}
	}
	if failed != nil {
		discardStaged(staged)
		return nil, failed
	}
	return staged, nil
}

// installStaged moves the staged files into place, in order.
func installStaged(staged []stagedAsset) error {
	for i, s := range staged {
		if err := replaceFile(s.tmp, s.dest); err != nil {
			discardStaged(staged[i:])
			return err
		}
	}
	return nil
}

func discardStaged(staged []stagedAsset) {
	for _, s := range staged {
		_ = os.Remove(s.tmp)
	}
}

// smokeTest runs the staged binary's --version, so a download that is intact
// but unusable (wrong platform, broken loader) is caught before it replaces
// the working one. The server's own CONSOLE_SERVE/CONSOLE_DAEMON are withheld:
// they would make the binary start a second server instead of answering.
func smokeTest(path string) error {
	if runtime.GOOS == "windows" {
		return nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, path, "--version")
	cmd.Env = utils.WithoutDaemonEnv(os.Environ())
	if out, err := cmd.CombinedOutput(); err != nil {
		return fmt.Errorf("new binary failed its self-check: %w: %s", err, strings.TrimSpace(string(out)))
	}
	return nil
}

// smokeTestStaged self-checks the staged binary, if the upgrade carries one.
func smokeTestStaged(staged []stagedAsset, binPath string) error {
	for _, s := range staged {
		if s.dest == binPath {
			return smokeTest(s.tmp)
		}
	}
	return nil
}

// downloadTo fetches url into a temporary file beside dest and returns its
// path. The bytes only become dest once installStaged runs, so a dropped
// connection can never leave a truncated binary in place. A non-empty sum is
// verified; a mismatch counts as a failed attempt.
func downloadTo(url, dest string, mode os.FileMode, sum string) (string, error) {
	var lastErr error
	for attempt := 0; attempt < downloadAttempts; attempt++ {
		if attempt > 0 {
			// A short backoff: the usual cause is a transient CDN blip.
			time.Sleep(time.Duration(attempt) * 2 * time.Second)
			fmt.Printf("Retrying %s (attempt %d/%d)...\n", filepath.Base(dest), attempt+1, downloadAttempts)
		}
		tmp, err := downloadOnce(url, dest, mode, sum)
		if err == nil {
			return tmp, nil
		}
		lastErr = err
	}
	return "", lastErr
}

func downloadOnce(url, dest string, mode os.FileMode, sum string) (string, error) {
	resp, err := upgradeClient.Get(url) //nolint:gosec // release asset URL is a fixed constant + suffix
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("download failed (%d): %s", resp.StatusCode, url)
	}
	if err := os.MkdirAll(filepath.Dir(dest), 0o755); err != nil {
		return "", err
	}
	tmp := fmt.Sprintf("%s.new-%d", dest, os.Getpid())
	out, err := os.OpenFile(tmp, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, mode)
	if err != nil {
		return "", err
	}
	h := sha256.New()
	_, copyErr := io.Copy(io.MultiWriter(out, h), resp.Body)
	closeErr := out.Close()
	if copyErr == nil {
		copyErr = closeErr
	}
	if copyErr == nil && sum != "" && hex.EncodeToString(h.Sum(nil)) != sum {
		copyErr = fmt.Errorf("checksum mismatch for %s", filepath.Base(dest))
	}
	if copyErr != nil {
		_ = os.Remove(tmp)
		return "", copyErr
	}
	return tmp, nil
}

// replaceFile moves src over dest atomically where the platform allows it.
//
// On Unix a rename over a running executable is fine (the kernel keeps the
// old inode alive for the running process). Windows refuses to replace a file
// that is open — and the running daemon has itself open — so there the target
// is renamed aside first and cleaned up afterwards.
func replaceFile(src, dest string) error {
	renameErr := os.Rename(src, dest)
	if renameErr == nil {
		return nil
	}
	if runtime.GOOS != "windows" {
		return renameErr
	}
	old := dest + ".old"
	_ = os.Remove(old)
	if err := os.Rename(dest, old); err != nil && !os.IsNotExist(err) {
		return err
	}
	if err := os.Rename(src, dest); err != nil {
		// Put the original back so a failed upgrade does not leave the
		// operator without a binary.
		_ = os.Rename(old, dest)
		return err
	}
	// The old image is still mapped by the running daemon; deleting it now
	// may fail and is not an error. Cleanup happens on the next upgrade.
	_ = os.Remove(old)
	return nil
}

// UpgradeOptions configures upgrade.
type UpgradeOptions struct {
	// Force upgrades even when this build already matches the published
	// commit, and re-downloads files that already match the manifest, for
	// re-staging damaged sidecars.
	Force bool
}

// UpgradeDaemon downloads what changed in the latest release and restarts,
// unless this build already matches the published commit. Files that match
// the release manifest are not downloaded again.
func UpgradeDaemon(options UpgradeOptions) error {
	target, err := resolveUpgradeTarget()
	if err != nil {
		return err
	}

	current := ShortSHA(vcsSetting("vcs.revision"))
	if published := fetchPublishedCommit(); published != "" && !options.Force &&
		ShortSHA(published) == current && current != "dev" {
		fmt.Printf("Already up to date (%s). Nothing to do.\n", ShortSHA(published))
		fmt.Println("Run 'console upgrade --force' to re-download anyway.")
		return nil
	}

	before := daemon.GetStatus()
	wasRunning := before.Running || before.Restarting
	port := before.Port
	host := before.Host
	if port == "" || host == "" {
		cfg := daemon.LoadConfig(daemon.ConsoleDir())
		if port == "" {
			port = cfg.Port
		}
		if host == "" {
			host = cfg.Host
		}
	}

	fmt.Printf("Upgrading Console (%s)...\n", target.suffix)

	staged, err := stageUpgrade(target, options.Force)
	if err != nil {
		return err
	}
	if err := smokeTestStaged(staged, target.binPath); err != nil {
		discardStaged(staged)
		return err
	}
	if err := installStaged(staged); err != nil {
		return err
	}
	// An explicit upgrade is the way back from a locally built binary.
	_ = os.Remove(pinPath(target))
	if len(staged) == 0 {
		fmt.Println("Files already match the release; nothing downloaded.")
	} else {
		fmt.Printf("Binary swapped (%d file(s) downloaded).\n", len(staged))
	}

	if wasRunning {
		fmt.Println("Restarting daemon on the new binary...")
		if err := daemon.KillDaemon(before.Dir); err != nil {
			fmt.Printf("Could not stop old daemon: %v\n", err)
		}
		return StartDaemon(StartOptions{Port: port, Host: host, Daemon: true, Dev: before.Mode == daemon.ModeDev})
	}
	fmt.Println("Daemon was not running. Run 'console start' to launch the new binary.")
	return nil
}
