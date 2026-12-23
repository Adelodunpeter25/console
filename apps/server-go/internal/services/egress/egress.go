// Package egress lets one server on an account send its browser traffic out
// through another one: a local HTTP proxy on the borrowing server, carried over
// iroh to the lending server, which dials the site.
package egress

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
)

// ALPN names the server-to-server protocol on the iroh endpoint. Each stream
// starts with "host:port\n", is answered with "OK\n" or "ERR reason\n", and is
// then a raw byte pipe.
const ALPN = "console-egress/1"

// Settings is what the operator chose on this server.
type Settings struct {
	// Share lets the account's other servers use this server's internet.
	Share bool `json:"share"`
	// Via is the id of the server the browser goes through; empty is direct.
	Via string `json:"via"`
	// Panel is the same choice for a desktop app's browser panel on this machine.
	Panel string `json:"panel,omitempty"`
	// Fallback goes direct while the chosen server cannot be reached.
	Fallback bool `json:"fallback,omitempty"`
	// PanelPort keeps the panel proxy at one address across restarts, so the
	// app can apply it before the server answers.
	PanelPort int `json:"panelPort,omitempty"`
}

func settingsPath(dir string) string { return filepath.Join(dir, "egress.json") }
func peersPath(dir string) string    { return filepath.Join(dir, "egress-peers.json") }

// LoadSettings returns the zero Settings when none were saved. A file that
// exists but cannot be read is an error, so callers never mistake it for direct.
func LoadSettings(dir string) (Settings, error) {
	var s Settings
	raw, err := os.ReadFile(settingsPath(dir))
	if errors.Is(err, os.ErrNotExist) {
		return s, nil
	}
	if err != nil {
		return s, err
	}
	return s, json.Unmarshal(raw, &s)
}

func SaveSettings(dir string, s Settings) error { return save(dir, settingsPath(dir), s) }

// SavePeers keeps the last peer list on disk for the CLI.
func SavePeers(dir string, peers []cloudauth.Peer) error { return save(dir, peersPath(dir), peers) }

func LoadPeers(dir string) []cloudauth.Peer {
	var peers []cloudauth.Peer
	if raw, err := os.ReadFile(peersPath(dir)); err == nil {
		_ = json.Unmarshal(raw, &peers)
	}
	return peers
}

func save(dir, path string, v any) error {
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	raw, err := json.MarshalIndent(v, "", "  ")
	if err != nil {
		return err
	}
	return os.WriteFile(path, raw, 0o600)
}

// FindPeer matches a server id or a name.
func FindPeer(peers []cloudauth.Peer, idOrName string) (cloudauth.Peer, bool) {
	for _, p := range peers {
		if p.ID == idOrName || strings.EqualFold(p.Name, idOrName) {
			return p, true
		}
	}
	return cloudauth.Peer{}, false
}

// Service is both ends: ServeStream when lending, ProxyURL when borrowing.
type Service struct {
	Dir string
	// Peers returns the account's other servers.
	Peers func() []cloudauth.Peer
	// Refresh fetches the peer list again.
	Refresh func(context.Context)
	// OnListen reports the local proxy port, so it is never port-forwarded.
	OnListen func(port int)

	mu     sync.Mutex
	open   func(nodeID string) (net.Conn, error)
	agent  string
	panel  string
	routes map[net.Conn]route

	applyMu sync.Mutex

	// openMu makes requests that arrive together find a server offline once.
	openMu sync.Mutex
	// down holds the servers found unreachable, by id, with the last check.
	down map[string]time.Time
}

// SetOpener installs the iroh dialer once the endpoint is bound.
func (s *Service) SetOpener(open func(nodeID string) (net.Conn, error)) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.open = open
}

// dial connects to addr the way pick says: directly, or through a chosen server.
// It goes direct instead of that server only when Fallback is on.
func (s *Service) dial(ctx context.Context, pick func(Settings) string, addr string) (net.Conn, error) {
	settings, err := LoadSettings(s.Dir)
	if err != nil {
		return nil, err
	}
	via := pick(settings)
	// Local addresses mean this machine and its network, whatever the route.
	if via == "" || isLocal(addr) {
		return direct(ctx, addr)
	}
	s.mu.Lock()
	open := s.open
	s.mu.Unlock()
	if open == nil {
		return nil, errors.New("egress: remote access is not running on this server")
	}
	peer, ok := FindPeer(s.Peers(), via)
	if !ok {
		s.Refresh(ctx)
		if peer, ok = FindPeer(s.Peers(), via); !ok {
			return nil, fmt.Errorf("egress: server %q is not on this account", via)
		}
	}
	if settings.Fallback {
		return s.dialOrDirect(ctx, open, peer, addr)
	}
	conn, err := open(peer.NodeID)
	if err != nil {
		return nil, fmt.Errorf("egress: %s is unreachable: %w", peer.Name, err)
	}
	if err := handshake(ctx, conn, addr); err != nil {
		_ = conn.Close()
		return nil, fmt.Errorf("egress: %s: %w", peer.Name, err)
	}
	return conn, nil
}
