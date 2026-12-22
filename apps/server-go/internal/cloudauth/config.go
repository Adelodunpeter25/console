// Package cloudauth ties this server to a Console account on the control plane:
// enrollment, heartbeat, and verification of the account tokens apps present.
package cloudauth

import (
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"sync"
)

var (
	fileCredential = "cloud-account.json"
	fileKeys       = "cloud-keys.json"
	// EnvAPI overrides the control plane address.
	EnvAPI = "CONSOLE_CONTROL_PLANE"
)

// Credential is what enrollment leaves on disk (0600). The secret never leaves
// the machine: the control plane only ever saw its hash. The relay binding is
// kept here too, so a restarted server resumes its tunnel without registering
// again, and so the relay can tell a returning server from a new claim.
type Credential struct {
	API          string `json:"api"`
	AccountID    string `json:"accountId,omitempty"`
	ServerID     string `json:"serverId"`
	Secret       string `json:"secret"`
	Account      string `json:"account"`
	TokenVersion int    `json:"tokenVersion"`
	RelayName    string `json:"relayName,omitempty"`
	RelayToken   string `json:"relayToken,omitempty"`
}

// ErrNotEnrolled is returned when no credential exists.
var ErrNotEnrolled = errors.New("this server is not signed in to a Console account")

var fileMu sync.Mutex

func LoadCredential(dir string) (*Credential, error) {
	fileMu.Lock()
	defer fileMu.Unlock()
	data, err := os.ReadFile(filepath.Join(dir, fileCredential))
	if errors.Is(err, os.ErrNotExist) {
		return nil, ErrNotEnrolled
	}
	if err != nil {
		return nil, err
	}
	var c Credential
	if json.Unmarshal(data, &c) != nil || c.ServerID == "" || c.Secret == "" || c.API == "" {
		return nil, ErrNotEnrolled
	}
	return &c, nil
}

func SaveCredential(dir string, c Credential) error {
	fileMu.Lock()
	defer fileMu.Unlock()
	return writePrivate(filepath.Join(dir, fileCredential), c)
}

func ClearCredential(dir string) error {
	fileMu.Lock()
	defer fileMu.Unlock()
	for _, name := range []string{fileCredential, fileKeys} {
		if err := os.Remove(filepath.Join(dir, name)); err != nil && !errors.Is(err, os.ErrNotExist) {
			return err
		}
	}
	return nil
}

func writePrivate(path string, v any) error {
	data, err := json.MarshalIndent(v, "", "  ")
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return err
	}
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, data, 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}

// ResolveAPI picks the control plane address: explicit value, then the
// environment, then fallback.
func ResolveAPI(explicit, fallback string) string {
	for _, v := range []string{explicit, os.Getenv(EnvAPI), fallback} {
		if v = strings.TrimRight(strings.TrimSpace(v), "/"); v != "" {
			return v
		}
	}
	return ""
}

// newSecret returns a random secret and its sha256, the only part sent out.
func newSecret() (secret, hash string, err error) {
	b := make([]byte, 32)
	if _, err = rand.Read(b); err != nil {
		return "", "", err
	}
	secret = hex.EncodeToString(b)
	sum := sha256.Sum256([]byte(secret))
	return secret, hex.EncodeToString(sum[:]), nil
}
