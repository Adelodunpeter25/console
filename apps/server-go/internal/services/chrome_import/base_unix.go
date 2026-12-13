//go:build !windows

package chromeimport

import (
	"os"
	"path/filepath"
	"runtime"
)

// chromeBaseDir is Chrome's profile root per platform: ~/Library/... on
// macOS, %LOCALAPPDATA%\\Google\\Chrome\\User Data on Windows,
// ~/.config/google-chrome on Linux.
func chromeBaseDir() string {
	switch runtime.GOOS {
	case "linux":
		home, _ := os.UserHomeDir()
		return filepath.Join(home, ".config", "google-chrome")
	default:
		home, _ := os.UserHomeDir()
		return filepath.Join(home, "Library", "Application Support", "Google", "Chrome")
	}
}
