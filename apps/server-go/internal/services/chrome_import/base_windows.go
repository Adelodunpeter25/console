//go:build windows

package chromeimport

import (
	"os"
	"path/filepath"
)

// chromeBaseDir is Chrome's profile root on Windows:
// %LOCALAPPDATA%\\Google\\Chrome\\User Data.
func chromeBaseDir() string {
	if base := os.Getenv("LOCALAPPDATA"); base != "" {
		return filepath.Join(base, "Google", "Chrome", "User Data")
	}
	home, _ := os.UserHomeDir()
	return filepath.Join(home, "AppData", "Local", "Google", "Chrome", "User Data")
}
