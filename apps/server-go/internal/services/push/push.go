// Phone notifications for when no client is listening: each event is sealed to
// the phone's public key, so the account service and Google only carry bytes.
package push

import (
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/ecdh"
	"crypto/hkdf"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"log/slog"
	"os"
	"path/filepath"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

// A client reports presence every 30s while someone is at it.
const presentFor = 45 * time.Second

type Service struct {
	account *cloudauth.Service
	path    string

	mu      sync.Mutex
	devices map[string]string // account device id -> base64 P-256 public key
	shown   map[string]bool   // chats with a notification on a phone
	seen    time.Time
}

func NewService(dir string, account *cloudauth.Service) *Service {
	s := &Service{account: account, path: filepath.Join(dir, "push-devices.json"), devices: map[string]string{}, shown: map[string]bool{}}
	if raw, err := os.ReadFile(s.path); err == nil {
		_ = json.Unmarshal(raw, &s.devices)
	}
	return s
}

func (s *Service) Register(deviceID, publicKey string) error {
	if _, err := parseKey(publicKey); err != nil || deviceID == "" {
		return errors.New("a device id and P-256 public key are required")
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.devices[deviceID] = publicKey
	return s.save()
}

// Present records that someone is using a desktop, so phones stay quiet.
func (s *Service) Present() {
	s.mu.Lock()
	s.seen = time.Now()
	s.mu.Unlock()
}

func (s *Service) Handle(event *consolev1.NotificationEvent) {
	message := map[string]string{"kind": event.Kind, "session_id": event.SessionId}
	s.mu.Lock()
	defer s.mu.Unlock()
	silent := false
	switch event.Kind {
	case "done", "needs_attention":
		if time.Since(s.seen) < presentFor {
			return
		}
		s.shown[event.SessionId] = true
		message["title"], message["subtitle"], message["body"] = event.Title, event.Subtitle, event.Body
	case "read_state", "session_deleted":
		if !s.shown[event.SessionId] {
			return
		}
		delete(s.shown, event.SessionId)
		message["kind"], silent = "clear", true
	default:
		return
	}
	cred := s.account.Credential()
	if cred == nil || len(s.devices) == 0 {
		return
	}
	message["server_id"] = cred.ServerID
	raw, _ := json.Marshal(message)
	for id, key := range s.devices {
		go s.send(id, key, raw, silent)
	}
}

func (s *Service) send(deviceID, publicKey string, message []byte, silent bool) {
	box, err := seal(publicKey, message)
	if err == nil {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		err = s.account.Push(ctx, deviceID, box, silent)
	}
	if errors.Is(err, cloudauth.ErrDeviceGone) {
		s.mu.Lock()
		defer s.mu.Unlock()
		delete(s.devices, deviceID)
		err = s.save()
	}
	if err != nil {
		slog.Debug("push notification failed", "error", err)
	}
}

func (s *Service) save() error {
	raw, _ := json.Marshal(s.devices)
	return os.WriteFile(s.path, raw, 0o600)
}

func parseKey(publicKey string) (*ecdh.PublicKey, error) {
	raw, err := base64.StdEncoding.DecodeString(publicKey)
	if err != nil {
		return nil, err
	}
	return ecdh.P256().NewPublicKey(raw)
}

// seal returns base64(ephemeral public key | nonce | AES-256-GCM ciphertext).
func seal(publicKey string, plain []byte) (string, error) {
	peer, err := parseKey(publicKey)
	if err != nil {
		return "", err
	}
	own, err := ecdh.P256().GenerateKey(rand.Reader)
	if err != nil {
		return "", err
	}
	shared, err := own.ECDH(peer)
	if err != nil {
		return "", err
	}
	key, err := hkdf.Key(sha256.New, shared, nil, "console-push-v1", 32)
	if err != nil {
		return "", err
	}
	block, err := aes.NewCipher(key)
	if err != nil {
		return "", err
	}
	gcm, err := cipher.NewGCM(block)
	if err != nil {
		return "", err
	}
	nonce := make([]byte, gcm.NonceSize())
	if _, err := rand.Read(nonce); err != nil {
		return "", err
	}
	out := append(own.PublicKey().Bytes(), nonce...)
	return base64.StdEncoding.EncodeToString(gcm.Seal(out, nonce, plain, nil)), nil
}
