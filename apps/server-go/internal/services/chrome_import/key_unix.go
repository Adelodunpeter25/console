//go:build !windows

package chromeimport

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"os/exec"
	"time"
)

const keychainService = "Chrome Safe Storage"

// ErrNoKeychain says the keychain secret could not be read — denied access,
// non-macOS, or a headless session without a keychain to prompt.
var ErrNoKeychain = errors.New("chrome cookie key not available (grant keychain access, or run on a machine with a user session)")

func platformSafeStorageKeys(ctx context.Context) ([]string, error) {
	secret, err := keychainSecret(ctx, keychainService)
	if err != nil {
		return nil, err
	}
	return []string{secret}, nil
}

// keychainSecret runs `security find-generic-password -s <service> -w`.
func keychainSecret(ctx context.Context, service string) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, "security", "find-generic-password", "-s", service, "-w")
	out, err := cmd.Output()
	if err != nil {
		var exitErr *exec.ExitError
		if errors.As(err, &exitErr) && len(exitErr.Stderr) > 0 {
			return "", fmt.Errorf("%w: %s", ErrNoKeychain, bytes.TrimSpace(exitErr.Stderr))
		}
		return "", fmt.Errorf("%w: %v", ErrNoKeychain, err)
	}
	return string(bytes.TrimSpace(out)), nil
}

// tryDirectGCM is Windows-only in effect (raw master key); on Unix the
// keychain-derived materials never match it, so it always misses.
func tryDirectGCM(payload, key []byte) (string, bool) { return "", false }
