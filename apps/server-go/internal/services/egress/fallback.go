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
	// How often the chosen server is checked, so it is usually known to be
	// gone before a page asks for it.
	watchEvery = 5 * time.Second
	// A server that has not answered for this long is checked before use.
	freshFor = 8 * time.Second
	// How long a check waits: a sleeping machine never answers.
	pingTimeout = 4 * time.Second
	// A connection still unanswered after this gets a check alongside it.
	slowAfter = 2 * time.Second
	// The lender refuses its own loopback at once, without reaching any site,
	// so asking for it shows only whether the lender is there.
	pingAddr = "127.0.0.1:1"
)

type opener = func(nodeID string) (net.Conn, error)

// health is what is known about one lender.
type health struct {
	down bool
	seen time.Time
	// checking is closed when the check in flight ends.
	checking chan struct{}
}

func direct(ctx context.Context, addr string) (net.Conn, error) {
	return (&net.Dialer{Timeout: dialTimeout}).DialContext(ctx, "tcp", addr)
}

func ping(open opener, peer cloudauth.Peer) bool {
	answered := make(chan bool, 1)
	go func() {
		defer crashreport.Recover()
		conn, err := open(peer.NodeID)
		if err != nil {
			answered <- false
			return
		}
		defer conn.Close()
		ctx, cancel := context.WithTimeout(context.Background(), pingTimeout)
		defer cancel()
		// A refusal is an answer: that is for the user to see.
		err = handshake(ctx, conn, pingAddr)
		answered <- err == nil || errors.Is(err, errRefused)
	}()
	select {
	case ok := <-answered:
		return ok
	case <-time.After(pingTimeout):
		return false
	}
}

func (s *Service) healthOf(id string) *health {
	if s.health == nil {
		s.health = map[string]*health{}
	}
	if s.health[id] == nil {
		s.health[id] = &health{}
	}
	return s.health[id]
}

// check reports whether peer answers, sharing one check between callers. When
// the answer changes, open connections are cut so they take the new route.
func (s *Service) check(open opener, peer cloudauth.Peer) bool {
	s.mu.Lock()
	h := s.healthOf(peer.ID)
	if running := h.checking; running != nil {
		s.mu.Unlock()
		<-running
		return !s.isDown(peer.ID)
	}
	done := make(chan struct{})
	h.checking = done
	s.mu.Unlock()

	ok := ping(open, peer)

	s.mu.Lock()
	changed := h.down == ok
	h.down, h.checking = !ok, nil
	if ok {
		h.seen = time.Now()
	}
	s.mu.Unlock()
	close(done)
	if changed {
		if ok {
			slog.Info("egress: server is back", "server", peer.Name)
		} else {
			slog.Warn("egress: server is offline, going direct", "server", peer.Name)
		}
		s.cut(routeAgent)
		s.cut(routePanel)
	}
	return ok
}

func (s *Service) isDown(id string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	h := s.health[id]
	return h != nil && h.down
}

func (s *Service) fresh(id string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	h := s.health[id]
	return h != nil && time.Since(h.seen) < freshFor
}

// dialOrDirect goes through peer, or directly while peer is offline.
func (s *Service) dialOrDirect(ctx context.Context, open opener, peer cloudauth.Peer, addr string) (net.Conn, error) {
	if s.isDown(peer.ID) || (!s.fresh(peer.ID) && !s.check(open, peer)) {
		return direct(ctx, addr)
	}
	type result struct {
		conn net.Conn
		err  error
	}
	out := make(chan result, 1)
	tryCtx, cancel := context.WithCancel(ctx)
	go func() {
		defer crashreport.Recover()
		conn, err := open(peer.NodeID)
		if err == nil {
			if err = handshake(tryCtx, conn, addr); err != nil {
				// Passed in: conn is cleared before the close runs.
				go func(c net.Conn) { _ = c.Close() }(conn)
				conn = nil
			}
		}
		out <- result{conn, err}
	}()
	var r result
	select {
	case r = <-out:
		cancel()
	case <-time.After(slowAfter):
		// Either the site is slow or the lender is gone.
		if !s.check(open, peer) {
			cancel()
			go func() {
				defer crashreport.Recover()
				if late := <-out; late.conn != nil {
					_ = late.conn.Close()
				}
			}()
			return direct(ctx, addr)
		}
		r = <-out
		cancel()
	}
	if r.err == nil {
		return r.conn, nil
	}
	if !errors.Is(r.err, errRefused) && ctx.Err() == nil && !s.check(open, peer) {
		return direct(ctx, addr)
	}
	return nil, fmt.Errorf("egress: %s: %w", peer.Name, r.err)
}

// watch keeps the chosen lenders' health current while Fallback is on.
func (s *Service) watch() {
	for range time.Tick(watchEvery) {
		settings, err := LoadSettings(s.Dir)
		if err != nil || !settings.Fallback {
			continue
		}
		s.mu.Lock()
		open := s.open
		s.mu.Unlock()
		if open == nil {
			continue
		}
		for _, id := range []string{settings.Via, settings.Panel} {
			if peer, ok := FindPeer(s.Peers(), id); ok && id != "" {
				go func() {
					defer crashreport.Recover()
					s.check(open, peer)
				}()
			}
		}
	}
}

// offline reports whether traffic meant for via is going direct right now.
func (s *Service) offline(via string) bool {
	peer, ok := FindPeer(s.Peers(), via)
	return ok && s.isDown(peer.ID)
}

func (s *Service) forgetHealth() {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.health = nil
}
