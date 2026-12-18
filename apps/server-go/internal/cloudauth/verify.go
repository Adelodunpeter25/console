package cloudauth

import (
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"math/big"
	"os"
	"path/filepath"
	"sync"
	"time"
)

var errToken = errors.New("account token is invalid")

// Claims are the fields of a server access token the server relies on.
type Claims struct {
	Device string
	JTI    string
	Exp    int64
}

type tokenClaims struct {
	Iss          string `json:"iss"`
	Typ          string `json:"typ"`
	Device       string `json:"device"`
	Server       string `json:"server"`
	TokenVersion int    `json:"token_version"`
	Exp          int64  `json:"exp"`
	Jti          string `json:"jti"`
}

// verifier checks ES256 tokens against keys cached on disk, so a control plane
// outage never blocks requests.
type verifier struct {
	dir string
	api string
	cl  *client

	mu         sync.Mutex
	keys       map[string]*ecdsa.PublicKey
	lastFetch  time.Time
	serverID   string
	minVersion int
}

func newVerifier(dir string, cred *Credential) *verifier {
	v := &verifier{dir: dir, api: cred.API, cl: newClient(cred.API), serverID: cred.ServerID, minVersion: cred.TokenVersion}
	if data, err := os.ReadFile(filepath.Join(dir, fileKeys)); err == nil {
		v.load(data)
	}
	return v
}

func (v *verifier) load(data []byte) {
	var set struct {
		Keys []jwk `json:"keys"`
	}
	if json.Unmarshal(data, &set) != nil {
		return
	}
	keys := map[string]*ecdsa.PublicKey{}
	for _, k := range set.Keys {
		if k.Kty != "EC" || k.Crv != "P-256" {
			continue
		}
		x, errX := base64.RawURLEncoding.DecodeString(k.X)
		y, errY := base64.RawURLEncoding.DecodeString(k.Y)
		if errX != nil || errY != nil {
			continue
		}
		keys[k.Kid] = &ecdsa.PublicKey{Curve: elliptic.P256(), X: new(big.Int).SetBytes(x), Y: new(big.Int).SetBytes(y)}
	}
	if len(keys) > 0 {
		v.keys = keys
	}
}

// refresh fetches the signing keys; at most one fetch a minute unless force.
func (v *verifier) refresh(ctx context.Context, force bool) {
	v.mu.Lock()
	if !force && time.Since(v.lastFetch) < time.Minute {
		v.mu.Unlock()
		return
	}
	v.lastFetch = time.Now()
	v.mu.Unlock()

	var raw json.RawMessage
	if err := v.cl.do(ctx, "GET", "/.well-known/console-keys", "", nil, &raw); err != nil {
		return
	}
	v.mu.Lock()
	v.load(raw)
	v.mu.Unlock()
	_ = os.WriteFile(filepath.Join(v.dir, fileKeys), raw, 0o600)
}

func (v *verifier) setMinVersion(n int) {
	v.mu.Lock()
	if n > v.minVersion {
		v.minVersion = n
	}
	v.mu.Unlock()
}

func (v *verifier) minimumVersion() int {
	v.mu.Lock()
	defer v.mu.Unlock()
	return v.minVersion
}

func (v *verifier) key(kid string) *ecdsa.PublicKey {
	v.mu.Lock()
	defer v.mu.Unlock()
	return v.keys[kid]
}

func (v *verifier) verify(token string, now time.Time) (Claims, error) {
	parts := splitToken(token)
	if parts == nil {
		return Claims{}, errToken
	}
	var head struct{ Alg, Kid string }
	if !decodeJSON(parts[0], &head) || head.Alg != "ES256" {
		return Claims{}, errToken
	}
	pub := v.key(head.Kid)
	if pub == nil {
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		v.refresh(ctx, false)
		cancel()
		if pub = v.key(head.Kid); pub == nil {
			return Claims{}, errToken
		}
	}
	sig, err := base64.RawURLEncoding.DecodeString(parts[2])
	if err != nil || len(sig) != 64 {
		return Claims{}, errToken
	}
	sum := sha256.Sum256([]byte(parts[0] + "." + parts[1]))
	if !ecdsa.Verify(pub, sum[:], new(big.Int).SetBytes(sig[:32]), new(big.Int).SetBytes(sig[32:])) {
		return Claims{}, errToken
	}
	var c tokenClaims
	if !decodeJSON(parts[1], &c) {
		return Claims{}, errToken
	}
	if c.Iss != "console-control-plane" || c.Typ != "server_access" || c.Server != v.serverID || c.Device == "" {
		return Claims{}, errToken
	}
	if now.Unix() >= c.Exp || c.TokenVersion < v.minimumVersion() {
		return Claims{}, errToken
	}
	return Claims{Device: c.Device, JTI: c.Jti, Exp: c.Exp}, nil
}

func splitToken(t string) []string {
	var parts []string
	start := 0
	for i := 0; i < len(t); i++ {
		if t[i] == '.' {
			parts = append(parts, t[start:i])
			start = i + 1
		}
	}
	parts = append(parts, t[start:])
	if len(parts) != 3 {
		return nil
	}
	return parts
}

func decodeJSON(seg string, out any) bool {
	raw, err := base64.RawURLEncoding.DecodeString(seg)
	return err == nil && json.Unmarshal(raw, out) == nil
}
