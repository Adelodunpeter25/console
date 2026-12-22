package egress

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"net"
	"net/netip"
	"syscall"
	"time"
)

// Carrier-grade NAT space, which Tailscale also uses.
var cgnat = netip.MustParsePrefix("100.64.0.0/10")

// publicOnly keeps a borrower out of the lender's own machine and home network.
// It runs on the resolved address, so a hostname cannot rebind past it.
func publicOnly(_, address string, _ syscall.RawConn) error {
	ap, err := netip.ParseAddrPort(address)
	if err != nil {
		return err
	}
	ip := ap.Addr().Unmap()
	if !ip.IsGlobalUnicast() || ip.IsPrivate() || cgnat.Contains(ip) {
		return errors.New("private network addresses are blocked")
	}
	return nil
}

// allowed reports whether nodeID is one of this account's servers.
func (s *Service) allowed(ctx context.Context, nodeID string) bool {
	known := func() bool {
		for _, p := range s.Peers() {
			if p.NodeID == nodeID {
				return true
			}
		}
		return false
	}
	if known() {
		return true
	}
	// The borrower may have joined since the last check-in.
	s.Refresh(ctx)
	return known()
}

// ServeStream lends this server's connection to one stream from nodeID, which
// iroh has already authenticated.
func (s *Service) ServeStream(nodeID string, conn net.Conn) {
	defer conn.Close()
	ctx := context.Background()
	refuse := func(reason string) { _, _ = io.WriteString(conn, "ERR "+reason+"\n") }

	addr, err := readLineTimeout(ctx, conn)
	if err != nil {
		return
	}
	if settings, err := LoadSettings(s.Dir); err != nil || !settings.Share {
		refuse("internet sharing is off on that server")
		return
	}
	if !s.allowed(ctx, nodeID) {
		slog.Warn("egress: refused a server that is not on this account", "node_id", nodeID)
		refuse("that server is not on this account")
		return
	}
	dialer := net.Dialer{Timeout: 10 * time.Second, Control: publicOnly}
	upstream, err := dialer.DialContext(ctx, "tcp", addr)
	if err != nil {
		refuse(err.Error())
		return
	}
	// Cutting the site side ends the pipe without blocking on the iroh stream.
	defer s.track(routeLent, upstream)()
	if _, err := io.WriteString(conn, "OK\n"); err != nil {
		_ = upstream.Close()
		return
	}
	pipe(conn, upstream)
}
