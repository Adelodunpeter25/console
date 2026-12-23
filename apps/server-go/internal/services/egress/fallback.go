package egress

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

const (
	// A lender that is awake answers within its own dial timeout.
	answerTimeout = dialTimeout + 3*time.Second
	recheckAfter  = 20 * time.Second
	// The site a check asks the lender to reach.
	probeAddr = "cloudflare.com:443"
)

type opener = func(nodeID string) (net.Conn, error)

func direct(ctx context.Context, addr string) (net.Conn, error) {
	return (&net.Dialer{Timeout: dialTimeout}).DialContext(ctx, "tcp", addr)
}

// reach connects through peer. A refusal is an answer, so it is returned as
// errRefused; any other failure means peer could not be reached.
func (s *Service) reach(ctx context.Context, open opener, peer cloudauth.Peer, addr string) (net.Conn, error) {
	s.openMu.Lock()
	if s.isDown(peer.ID) {
		s.openMu.Unlock()
		return nil, errors.New("offline")
	}
	conn, err := open(peer.NodeID)
	if err != nil {
		s.markDown(peer)
		s.openMu.Unlock()
		return nil, err
	}
	s.openMu.Unlock()
	ctx2, cancel := context.WithTimeout(ctx, answerTimeout)
	defer cancel()
	if err := handshake(ctx2, conn, addr); err != nil {
		go func() { _ = conn.Close() }()
		// The browser giving up says nothing about the peer.
		if !errors.Is(err, errRefused) && ctx.Err() == nil {
			s.markDown(peer)
		}
		return nil, err
	}
	return conn, nil
}

// dialOrDirect goes through peer, or directly while peer is offline.
func (s *Service) dialOrDirect(ctx context.Context, open opener, peer cloudauth.Peer, addr string) (net.Conn, error) {
	if s.isDown(peer.ID) {
		s.recheck(open, peer)
		return direct(ctx, addr)
	}
	conn, err := s.reach(ctx, open, peer, addr)
	switch {
	case err == nil:
		return conn, nil
	case s.isDown(peer.ID):
		return direct(ctx, addr)
	default:
		return nil, fmt.Errorf("egress: %s: %w", peer.Name, err)
	}
}

func (s *Service) isDown(id string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	_, down := s.down[id]
	return down
}

func (s *Service) markDown(peer cloudauth.Peer) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if _, down := s.down[peer.ID]; !down {
		slog.Warn("egress: server is offline, going direct", "server", peer.Name)
	}
	if s.down == nil {
		s.down = map[string]time.Time{}
	}
	s.down[peer.ID] = time.Now()
}

// recheck looks for an offline peer in the background, at most once per
// recheckAfter, and moves traffic back to it when it answers.
func (s *Service) recheck(open opener, peer cloudauth.Peer) {
	s.mu.Lock()
	last, down := s.down[peer.ID]
	due := down && time.Since(last) >= recheckAfter
	if due {
		s.down[peer.ID] = time.Now()
	}
	s.mu.Unlock()
	if !due {
		return
	}
	go func() {
		defer crashreport.Recover()
		conn, err := open(peer.NodeID)
		if err != nil {
			return
		}
		defer conn.Close()
		ctx, cancel := context.WithTimeout(context.Background(), answerTimeout)
		defer cancel()
		// A refusal means it is back too: that is for the user to see.
		if err := handshake(ctx, conn, probeAddr); err != nil && !errors.Is(err, errRefused) {
			return
		}
		s.mu.Lock()
		delete(s.down, peer.ID)
		s.mu.Unlock()
		slog.Info("egress: server is back", "server", peer.Name)
		s.cut(routeAgent)
		s.cut(routePanel)
	}()
}

// offline reports whether traffic meant for via is going direct right now.
func (s *Service) offline(via string) bool {
	peer, ok := FindPeer(s.Peers(), via)
	if !ok || !s.isDown(peer.ID) {
		return false
	}
	s.mu.Lock()
	open := s.open
	s.mu.Unlock()
	if open != nil {
		s.recheck(open, peer)
	}
	return true
}

func (s *Service) forgetDown() {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.down = nil
}
