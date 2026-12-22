package browser

import (
	"log/slog"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
)

// reclaimProfile stops a headless browser that outlived the server which
// started it and still holds the profile, so a new one can start. Snap drops
// the kill-with-parent signal chromedp sets, which is how one gets left behind.
func reclaimProfile(dir string) {
	pid := orphanHolding(dir)
	if pid == 0 {
		return
	}
	slog.Warn("browser: stopping an orphaned browser that holds the profile", "pid", pid)
	_ = sysproc.TermProcess(pid)
	for i := 0; i < 50 && sysproc.Alive(pid); i++ {
		time.Sleep(100 * time.Millisecond)
	}
	if orphanHolding(dir) == pid {
		_ = sysproc.KillProcess(pid)
	}
}

// orphanHolding returns the pid holding dir when it is safe to stop: a headless
// browser on this machine, using exactly this profile, whose parent is gone.
// A browser still owned by another running server keeps that server as parent.
func orphanHolding(dir string) int {
	// The lock is a symlink named "<host>-<pid>".
	lock, err := os.Readlink(filepath.Join(dir, "SingletonLock"))
	if err != nil {
		return 0
	}
	host, _ := os.Hostname()
	cut := strings.LastIndex(lock, "-")
	if cut < 0 || lock[:cut] != host {
		return 0
	}
	pid, err := strconv.Atoi(lock[cut+1:])
	if err != nil || pid <= 1 {
		return 0
	}
	cmdline, err := os.ReadFile("/proc/" + lock[cut+1:] + "/cmdline")
	if err != nil {
		return 0
	}
	// Chrome may rewrite its command line with spaces instead of NULs.
	args := strings.FieldsFunc(string(cmdline), func(r rune) bool { return r == 0 || r == ' ' })
	headless := slices.ContainsFunc(args, func(a string) bool { return strings.HasPrefix(a, "--headless") })
	if !headless || !slices.Contains(args, "--user-data-dir="+dir) {
		return 0
	}
	stat, err := os.ReadFile("/proc/" + lock[cut+1:] + "/stat")
	if err != nil {
		return 0
	}
	fields := strings.Fields(string(stat[strings.LastIndexByte(string(stat), ')')+1:]))
	if len(fields) < 2 {
		return 0
	}
	// An orphan is adopted by init, or by the user's systemd.
	parent, err := os.ReadFile("/proc/" + fields[1] + "/comm")
	if err != nil || (fields[1] != "1" && strings.TrimSpace(string(parent)) != "systemd") {
		return 0
	}
	return pid
}
