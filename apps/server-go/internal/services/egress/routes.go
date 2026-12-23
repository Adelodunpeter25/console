package egress

import (
	"context"
	"errors"
	"net"
	"net/netip"
	"strings"
	"time"
)

const dialTimeout = 10 * time.Second

func isLocal(addr string) bool {
	host, _, err := net.SplitHostPort(addr)
	if err != nil {
		host = addr
	}
	host = strings.ToLower(strings.TrimSuffix(host, "."))
	if host == "localhost" || strings.HasSuffix(host, ".localhost") || strings.HasSuffix(host, ".local") {
		return true
	}
	ip, err := netip.ParseAddr(host)
	if err != nil {
		return false
	}
	ip = ip.Unmap()
	return !ip.IsGlobalUnicast() || ip.IsPrivate() || cgnat.Contains(ip)
}

// route says which setting an open connection depends on.
type route int

const (
	routeAgent route = iota
	routePanel
	routeLent
)

// track registers a connection so a settings change can cut it; call the
// returned func when it ends.
func (s *Service) track(r route, conn net.Conn) func() {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.routes == nil {
		s.routes = map[net.Conn]route{}
	}
	s.routes[conn] = r
	return func() {
		s.mu.Lock()
		defer s.mu.Unlock()
		delete(s.routes, conn)
	}
}

func (s *Service) cut(r route) {
	s.mu.Lock()
	var stale []net.Conn
	for conn, kind := range s.routes {
		if kind == r {
			stale = append(stale, conn)
		}
	}
	s.mu.Unlock()
	for _, conn := range stale {
		// An iroh stream's Close can wait behind a blocked read.
		go func() { _ = conn.Close() }()
	}
}

// Change is a partial update; nil fields stay as they are.
type Change struct {
	Share    *bool   `json:"share"`
	Fallback *bool   `json:"fallback"`
	Via      *string `json:"via"`
	Panel    *string `json:"panel"`
}

// ErrUnknownServer rejects a route to a server this account does not have.
var ErrUnknownServer = errors.New("that server is not on this account")

// Apply saves the change and cuts the connections that used the old settings.
func (s *Service) Apply(ctx context.Context, c Change) (Settings, error) {
	s.applyMu.Lock()
	defer s.applyMu.Unlock()
	old, err := LoadSettings(s.Dir)
	if err != nil {
		return old, err
	}
	next := old
	for _, f := range []struct {
		from *string
		to   *string
	}{{c.Via, &next.Via}, {c.Panel, &next.Panel}} {
		if f.from == nil || *f.from == *f.to {
			continue
		}
		if id := *f.from; id != "" {
			if _, ok := FindPeer(s.Peers(), id); !ok {
				s.Refresh(ctx)
				if _, ok := FindPeer(s.Peers(), id); !ok {
					return old, ErrUnknownServer
				}
			}
		}
		*f.to = *f.from
	}
	if c.Share != nil {
		next.Share = *c.Share
	}
	if c.Fallback != nil {
		next.Fallback = *c.Fallback
	}
	if err := SaveSettings(s.Dir, next); err != nil {
		return old, err
	}
	if next.Fallback != old.Fallback {
		s.forgetHealth()
		s.cut(routeAgent)
		s.cut(routePanel)
	}
	if next.Via != old.Via {
		s.cut(routeAgent)
	}
	if next.Panel != old.Panel {
		s.cut(routePanel)
	}
	if old.Share && !next.Share {
		s.cut(routeLent)
	}
	return next, nil
}
