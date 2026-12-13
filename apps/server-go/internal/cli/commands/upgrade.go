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
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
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

// publishedCommitURL is the release asset naming the commit the published
// binary was built from, written by the release workflow.
func publishedCommitURL() string { return upgradeURL("console-server.commit") }

// fetchPublishedCommit reads the published commit, or "" when the release
// does not carry one (an older release, or an asset that failed to upload).
// Best-effort by design: a missing stamp must never block an upgrade.
func fetchPublishedCommit() string {
	resp, err := upgradeClient.Get(publishedCommitURL()) //nolint:gosec // fixed release URL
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
	voxlAt := func(dir string) string {
		if voxlFile == "" {
			return ""
		}
		return filepath.Join(dir, voxlFile)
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
	}, nil
}

// isGoBuildTemp reports whether exe is a `go run`/`go test` temp binary
// (never a real install target).
func isGoBuildTemp(exe string) bool {
	return strings.Contains(exe, string(filepath.Separator)+"go-build") ||
		strings.HasSuffix(exe, ".test") ||
		strings.Contains(exe, string(filepath.Separator)+"Temp"+string(filepath.Separator))
}

// downloadTo fetches url into dest atomically: the bytes land in a temporary
// file beside it and only replace dest once the whole body has arrived, so a
// dropped connection can never leave a truncated binary in place.
func downloadTo(url, dest string, mode os.FileMode) error {
	var lastErr error
	for attempt := 0; attempt < downloadAttempts; attempt++ {
		if attempt > 0 {
			// A short backoff: the usual cause is a transient CDN blip.
			time.Sleep(time.Duration(attempt) * 2 * time.Second)
			fmt.Printf("Retrying %s (attempt %d/%d)...\n", filepath.Base(dest), attempt+1, downloadAttempts)
		}
		lastErr = downloadOnce(url, dest, mode)
		if lastErr == nil {
			return nil
		}
	}
	return lastErr
}

func downloadOnce(url, dest string, mode os.FileMode) error {
	resp, err := upgradeClient.Get(url) //nolint:gosec // release asset URL is a fixed constant + suffix
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("download failed (%d): %s", resp.StatusCode, url)
	}
	if err := os.MkdirAll(filepath.Dir(dest), 0o755); err != nil {
		return err
	}
	tmp := fmt.Sprintf("%s.new-%d", dest, os.Getpid())
	out, err := os.OpenFile(tmp, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, mode)
	if err != nil {
		return err
	}
	_, copyErr := io.Copy(out, resp.Body)
	closeErr := out.Close()
	if copyErr != nil {
		_ = os.Remove(tmp)
		return copyErr
	}
	if closeErr != nil {
		_ = os.Remove(tmp)
		return closeErr
	}
	return replaceFile(tmp, dest)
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
	// commit, for re-staging damaged sidecars.
	Force bool
}

// UpgradeDaemon downloads the latest binary + fff sidecar and restarts, unless
// this build already matches the published commit.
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
	wasRunning := before.Running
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

	// Everything downloads in parallel: the four assets are independent, and
	// serially they turn one slow CDN response into a four-times-longer wait.
	// The main binary is mandatory; the sidecars are best-effort, because a
	// server without the computer-use driver is degraded but usable.
	type asset struct {
		url, dest string
		mode      os.FileMode
		required  bool
		note      string
	}
	assets := []asset{
		{upgradeURL(target.binAsset), target.binPath, 0o755, true, ""},
		{upgradeURL(target.libAsset), target.libPath, 0o644, true, ""},
		{upgradeURL(target.cuaAsset), target.cuaPath, 0o644, false, "computer-use will be unavailable"},
	}
	if target.voxlPath != "" {
		assets = append(assets, asset{upgradeURL(target.voxlAsset), target.voxlPath, 0o644, false, "Computer tab may be unavailable"})
	}

	errs := make([]error, len(assets))
	var wg sync.WaitGroup
	for i, a := range assets {
		wg.Add(1)
		go func(i int, a asset) {
			defer wg.Done()
			errs[i] = downloadTo(a.url, a.dest, a.mode)
		}(i, a)
	}
	wg.Wait()
	for i, a := range assets {
		if errs[i] == nil {
			continue
		}
		if a.required {
			return errs[i]
		}
		fmt.Printf("NOTE: %s not updated (%v); %s.\n", filepath.Base(a.dest), errs[i], a.note)
	}
	fmt.Println("Binary swapped.")

	if wasRunning {
		fmt.Println("Restarting daemon on the new binary...")
		if before.Pid != 0 {
			if err := daemon.KillDaemon(before.Pid); err != nil {
				fmt.Printf("Could not stop old daemon: %v\n", err)
			}
		}
		return StartDaemon(StartOptions{Port: port, Host: host, Daemon: true, Dev: before.Mode == daemon.ModeDev})
	}
	fmt.Println("Daemon was not running. Run 'console start' to launch the new binary.")
	return nil
}
