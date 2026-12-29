package browser

import (
	"os"
	"path/filepath"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

const tempProfilePrefix = "console-browser-profile-"

func defaultProfileDir() string { return filepath.Join(utils.ProjectsDir(), "browser-profile") }

// CleanLeftovers stops the browsers and removes the preview profiles that a
// killed server left behind. Those another running server uses are kept.
func CleanLeftovers() {
	defer crashreport.Recover()
	reclaimProfile(defaultProfileDir())
	dirs, _ := filepath.Glob(filepath.Join(os.TempDir(), tempProfilePrefix+"*"))
	for _, dir := range dirs {
		stopOrphans(dir)
		if profileInUse(dir) {
			continue
		}
		// Without a lock its browser may be about to start.
		_, lockErr := os.Lstat(filepath.Join(dir, "SingletonLock"))
		info, err := os.Stat(dir)
		if err != nil || !info.IsDir() || (lockErr != nil && time.Since(info.ModTime()) < time.Minute) {
			continue
		}
		_ = os.RemoveAll(dir)
	}
}
