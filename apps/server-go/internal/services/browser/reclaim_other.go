//go:build !linux

package browser

import (
	"os"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
)

func reclaimProfile(string) {}

func stopOrphans(string) {}

// profileInUse reports whether a browser still holds dir.
func profileInUse(dir string) bool {
	// Windows refuses to delete the lock file of a running browser.
	if err := os.Remove(filepath.Join(dir, "lockfile")); err != nil && !os.IsNotExist(err) {
		return true
	}
	lock, err := os.Readlink(filepath.Join(dir, "SingletonLock"))
	if err != nil {
		return false
	}
	pid, err := strconv.Atoi(lock[strings.LastIndex(lock, "-")+1:])
	return err != nil || sysproc.Alive(pid)
}
