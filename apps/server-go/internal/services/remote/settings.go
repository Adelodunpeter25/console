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
)

// EnvFlag turns the whole feature on. Without it the protocol is not served,
// nothing extra is sent to the account, and the agent is told nothing.
const EnvFlag = "CONSOLE_REMOTE_SERVERS"

// Enabled reports whether the remoteServers feature flag is on.
func Enabled() bool { return os.Getenv(EnvFlag) == "1" }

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

func SaveSettings(dir string, s Settings) error { return writeJSON(settingsPath(dir), s) }

func writeJSON(path string, v any) error {
	raw, err := json.MarshalIndent(v, "", "  ")
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return err
	}
	// Renamed into place, so the running server never reads half a file that
	// the command line is writing.
	tmp, err := os.CreateTemp(filepath.Dir(path), ".tmp-*")
	if err != nil {
		return err
	}
	_, err = tmp.Write(raw)
	if closeErr := tmp.Close(); err == nil {
		err = closeErr
	}
	if err == nil {
		err = os.Rename(tmp.Name(), path)
	}
	if err != nil {
		_ = os.Remove(tmp.Name())
	}
	return err
}
