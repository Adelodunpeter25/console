// Package remote lets the agent on one server run tools on the account's other
// servers. The target decides for itself: it checks its own switch, and that
// the caller is a server on the same account, on every request.
package remote

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"slices"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Feature is the name under which the whole feature is saved as on or off, and
// EnvFlag what decides until something is saved. While it is off, every request
// from another server is refused, nothing extra is sent to the account, and the
// agent is told nothing.
const (
	Feature = "remoteServers"
	EnvFlag = "CONSOLE_REMOTE_SERVERS"
)

// ErrOff answers a call for another server while the feature is off here.
var ErrOff error = &Refused{Reason: "not run: working on other servers is turned off on this server. The user can turn it on with 'console servers enable'"}

// Enabled reports whether the feature is on, on this server.
func Enabled() bool { return EnabledIn(utils.ConsoleStorageDir()) }

// EnabledIn is Enabled for the server that keeps its data in dir.
func EnabledIn(dir string) bool {
	if on, saved := utils.Feature(dir, Feature); saved {
		return on
	}
	return os.Getenv(EnvFlag) == "1"
}

// Settings is what the operator chose on this server.
type Settings struct {
	// Allow lets the account's other servers work here.
	Allow bool `json:"allow"`
	// Exclude lists servers, by id, that may not although Allow is on.
	Exclude []string `json:"exclude,omitempty"`
}

func (s Settings) permits(serverID string) bool {
	return s.Allow && !slices.Contains(s.Exclude, serverID)
}

func settingsPath(dir string) string { return filepath.Join(dir, "remote-servers.json") }

// LoadSettings returns the zero Settings, which allow nothing, when none were
// saved. A file that cannot be read is an error, never permission.
func LoadSettings(dir string) (Settings, error) {
	var s Settings
	raw, err := os.ReadFile(settingsPath(dir))
	if errors.Is(err, os.ErrNotExist) {
		return s, nil
	}
	if err != nil {
		return s, err
	}
	if err := json.Unmarshal(raw, &s); err != nil {
		return Settings{}, err
	}
	return s, nil
}

func SaveSettings(dir string, s Settings) error { return utils.WriteJSON(settingsPath(dir), s) }
