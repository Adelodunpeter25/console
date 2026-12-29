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
	// The lock is a symlink named "<host>-<pid>".
	lock, err := os.Readlink(filepath.Join(dir, "SingletonLock"))
	if err != nil {
		return
	}
	host, _ := os.Hostname()
	cut := strings.LastIndex(lock, "-")
	if cut < 0 || lock[:cut] != host {
		return
	}
	if pid, err := strconv.Atoi(lock[cut+1:]); err == nil {
		stopOrphan(pid, dir)
	}
}

// stopOrphans is reclaimProfile without the lock: a sandboxed browser has its
// own temporary directory, so the lock is not where the server can see it.
func stopOrphans(dir string) {
	for _, pid := range browsersUsing(dir) {
		stopOrphan(pid, dir)
	}
}

func profileInUse(dir string) bool { return len(browsersUsing(dir)) > 0 }

func stopOrphan(pid int, dir string) {
	if !isOrphan(pid, dir) {
		return
	}
	slog.Warn("browser: stopping an orphaned browser that holds the profile", "pid", pid)
	_ = sysproc.TermProcess(pid)
	for i := 0; i < 50 && isOrphan(pid, dir); i++ {
		time.Sleep(100 * time.Millisecond)
	}
	if isOrphan(pid, dir) {
		_ = sysproc.KillProcess(pid)
		time.Sleep(100 * time.Millisecond)
	}
}

func browsersUsing(dir string) []int {
	entries, _ := os.ReadDir("/proc")
	var pids []int
	for _, entry := range entries {
		if pid, err := strconv.Atoi(entry.Name()); err == nil && slices.Contains(cmdline(pid), "--user-data-dir="+dir) {
			pids = append(pids, pid)
		}
	}
	return pids
}

func cmdline(pid int) []string {
	raw, _ := os.ReadFile("/proc/" + strconv.Itoa(pid) + "/cmdline")
	// Chrome may rewrite its command line with spaces instead of NULs.
	return strings.FieldsFunc(string(raw), func(r rune) bool { return r == 0 || r == ' ' })
}

// isOrphan reports whether pid is safe to stop: a headless browser using
// exactly this profile, whose parent is gone. A browser still owned by another
// running server keeps that server as parent.
func isOrphan(pid int, dir string) bool {
	if pid <= 1 {
		return false
	}
	args := cmdline(pid)
	headless := slices.ContainsFunc(args, func(a string) bool { return strings.HasPrefix(a, "--headless") })
	child := slices.ContainsFunc(args, func(a string) bool { return strings.HasPrefix(a, "--type=") })
	if !headless || child || !slices.Contains(args, "--user-data-dir="+dir) {
		return false
	}
	stat, err := os.ReadFile("/proc/" + strconv.Itoa(pid) + "/stat")
	if err != nil {
		return false
	}
	fields := strings.Fields(string(stat[strings.LastIndexByte(string(stat), ')')+1:]))
	// In a container the server itself can be process 1.
	if len(fields) < 2 || fields[1] == strconv.Itoa(os.Getpid()) {
		return false
	}
	// An orphan is adopted by init, or by the user's systemd.
	parent, err := os.ReadFile("/proc/" + fields[1] + "/comm")
	return err == nil && (fields[1] == "1" || strings.TrimSpace(string(parent)) == "systemd")
}
