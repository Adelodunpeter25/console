//go:build windows

package chromeimport

import (
	"context"
	"crypto/aes"
	"crypto/cipher"
	"encoding/base64"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"unsafe"

	"github.com/MoeForge/moego/json"
	"golang.org/x/sys/windows"
)

// ErrNoKeychain mirrors the Unix key file: on Windows the cookie key comes
// from DPAPI instead of a keychain, and this error names that failure.
var ErrNoKeychain = errors.New("chrome cookie key not available (DPAPI could not decrypt the Chrome master key)")

// platformSafeStorageKeys returns the DPAPI-decrypted Chrome master key as
// a base64 string, which decryptCookieValue expands back to the raw key
// bytes (see keyMaterials). Windows cookie values are AES-256-GCM under
// that master key directly — no PBKDF2 — so the GCM path in decrypt.go
// handles them: on Windows the PBKDF2 derivations simply never match and
// the direct-key GCM attempt succeeds. The direct attempt is added in
// decryptCookieValue via isWindowsMasterKey below.
func platformSafeStorageKeys(_ context.Context) ([]string, error) {
	key, err := chromeMasterKey()
	if err != nil {
		return nil, err
	}
	return []string{base64.StdEncoding.EncodeToString(key)}, nil
}

// chromeMasterKey reads <profile>/Local State's os_crypt.encrypted_key
// (base64 "DPAPI"-prefixed), strips the prefix, and DPAPI-decrypts it.
func chromeMasterKey() ([]byte, error) {
	base := chromeBaseDir()
	if base == "" {
		return nil, fmt.Errorf("%w: Chrome profile not found", ErrNoKeychain)
	}
	data, err := os.ReadFile(filepath.Join(base, "Local State"))
	if err != nil {
		return nil, fmt.Errorf("%w: %v", ErrNoKeychain, err)
	}
	var doc struct {
		OSCrypt struct {
			EncryptedKey string `json:"encrypted_key"`
		} `json:"os_crypt"`
	}
	if err := json.Unmarshal(data, &doc); err != nil {
		return nil, fmt.Errorf("%w: %v", ErrNoKeychain, err)
	}
	raw, err := base64.StdEncoding.DecodeString(doc.OSCrypt.EncryptedKey)
	if err != nil {
		return nil, fmt.Errorf("%w: %v", ErrNoKeychain, err)
	}
	payload := raw
	if len(payload) > 5 && string(payload[:5]) == "DPAPI" {
		payload = payload[5:]
	}
	plain, err := dpapiDecrypt(payload)
	if err != nil {
		return nil, fmt.Errorf("%w: %v", ErrNoKeychain, err)
	}
	return plain, nil
}

func dpapiDecrypt(ciphertext []byte) ([]byte, error) {
	windows.LocalFree(0)
	in := windows.DataBlob{Size: uint32(len(ciphertext))}
	if len(ciphertext) > 0 {
		in.Data = &ciphertext[0]
	}
	var out windows.DataBlob
	if err := windows.CryptUnprotectData(&in, nil, nil, 0, nil, windows.CRYPTPROTECT_UI_FORBIDDEN, &out); err != nil {
		return nil, err
	}
	defer windows.LocalFree(windows.Handle(unsafe.Pointer(out.Data)))
	plain := make([]byte, out.Size)
	copy(plain, unsafe.Slice(out.Data, int(out.Size)))
	return plain, nil
}

// tryDirectGCM decrypts a Windows v10 cookie value under the raw master
// key material directly (AES-256-GCM, nonce prefix, no host binding, no
// PBKDF2). decryptCookieValue tries it for every material on every
// platform; on Unix a derived key never matches this way, so it is a
// harmless extra probe there.
func tryDirectGCM(payload, key []byte) (string, bool) {
	if len(key) != 32 || len(payload) < 12+16+1 {
		return "", false
	}
	block, err := aes.NewCipher(key)
	if err != nil {
		return "", false
	}
	gcm, err := cipher.NewGCM(block)
	if err != nil {
		return "", false
	}
	plain, err := gcm.Open(nil, payload[:12], payload[12:], nil)
	if err != nil {
		return "", false
	}
	value := string(plain)
	if !safePlaintext(value) {
		return "", false
	}
	return value, true
}
