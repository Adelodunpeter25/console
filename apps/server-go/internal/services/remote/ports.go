package remote

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"net"
	"strconv"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/egress"
)

// A port forward shows a web page served on another server in this one's own
// apps. A listener on this machine's loopback address hands each connection to
// the other server, which connects it to its own loopback address.

const (
	portDialTimeout = 5 * time.Second
	// portCheckEvery is how often a forward makes sure it is still of use, and
	// portMisses how many times in a row it may find that it is not.
	portCheckEvery = 20 * time.Second
	portMisses     = 3
)

type portRef struct {
	Chat string `json:"chat"`
	Port int    `json:"port"`
	// Check only asks whether something listens there.
	Check bool `json:"check,omitempty"`
}

func dialLocal(ctx context.Context, port int) (net.Conn, error) {
	ctx, cancel := context.WithTimeout(ctx, portDialTimeout)
	defer cancel()
	var d net.Dialer
	conn, err := d.DialContext(ctx, "tcp", net.JoinHostPort("127.0.0.1", strconv.Itoa(port)))
	if err != nil {
		// Some dev servers listen on IPv6 only.
		if conn, err6 := d.DialContext(ctx, "tcp", net.JoinHostPort("::1", strconv.Itoa(port))); err6 == nil {
			return conn, nil
		}
	}
	return conn, err
}

// openPort connects a request from another server to a port here.
func (s *Service) openPort(ctx context.Context, peer cloudauth.Peer, in portRef) (net.Conn, error) {
	if !idPattern.MatchString(in.Chat) || in.Port < 1 || in.Port > 65535 {
		return nil, refusedf("the request could not be read")
	}
	s.touch(peer, in.Chat)
	conn, err := dialLocal(ctx, in.Port)
	if err != nil {
		return nil, refusedf("nothing answers on port %d there", in.Port)
	}
	return conn, nil
}

// serveTunnel joins the caller to upstream until either ends or the guest is
// stopped.
func (s *Service) serveTunnel(peer cloudauth.Peer, chat string, conn, upstream net.Conn) {
	s.mu.Lock()
	if s.tunnels == nil {
		s.tunnels = map[net.Conn]string{}
	}
	owner := ownerOf(peer.ID, chat)
	s.tunnels[upstream], s.tunnels[conn] = owner, owner
	s.mu.Unlock()
	defer func() {
		s.mu.Lock()
		delete(s.tunnels, upstream)
		delete(s.tunnels, conn)
		s.mu.Unlock()
	}()
	// Turned off while it connected: nothing else would end it.
	if settings, err := s.permissions(); err != nil || !settings.permits(peer.ID) {
		_ = upstream.Close()
		return
	}
	egress.Pipe(conn, upstream)
}

// closeTunnels is called with the mutex held.
func (s *Service) closeTunnels(owner string) {
	for conn, of := range s.tunnels {
		if of == owner {
			// Closing a direct connection can wait behind a blocked read.
			go func() {
				defer crashreport.Recover()
				_ = conn.Close()
			}()
		}
	}
}

// buffered is a connection whose first bytes were already read into r.
type buffered struct {
	net.Conn
	r *bufio.Reader
}

func (b buffered) Read(p []byte) (int, error) { return b.r.Read(p) }

func (b buffered) CloseWrite() error {
	switch c := b.Conn.(type) {
	case interface{ CloseWrite() error }:
		return c.CloseWrite()
	case interface{ HalfClose() error }:
		return c.HalfClose()
	}
	return nil
}

// Forward is a port of another server that is open on this one.
type Forward struct {
	Server string
	// Port is the port there, and Local the one here.
	Port, Local int

	chat     string
	peer     cloudauth.Peer
	listener net.Listener
	nudge    chan struct{}
	ctx      context.Context
	cancel   context.CancelFunc
}

// ForwardPort opens a port of another server here, or returns the forward that
// already does. wanted reports whether the user still has it open, and closed
// runs when it ends.
func (s *Service) ForwardPort(ctx context.Context, server, chat string, port int, wanted func(local int) bool, closed func(local int)) (*Forward, error) {
	peer, err := s.find(ctx, server)
	if err != nil {
		return nil, err
	}
	for _, f := range s.Forwards(chat) {
		if f.peer.ID == peer.ID && f.Port == port {
			return f, nil
		}
	}
	if err := s.remember(chat, peer); err != nil {
		return nil, err
	}
	if err := s.reach(ctx, peer); err != nil {
		return nil, err
	}
	name := cleanName(peer.Name)
	if err := s.exchange(ctx, peer, "port", portRef{Chat: chat, Port: port, Check: true}, nil, nil, 0, nil); err != nil {
		if isRefused(err) {
			return nil, refusedf("%s: %s", name, err)
		}
		return nil, refusedf("%s did not answer (%v)", name, err)
	}
	listener, err := listenLocal(ctx, port)
	if err != nil {
		return nil, err
	}
	f := &Forward{Server: name, Port: port, Local: listener.Addr().(*net.TCPAddr).Port, chat: chat, peer: peer,
		listener: listener, nudge: make(chan struct{}, 1)}
	f.ctx, f.cancel = context.WithCancel(context.Background())
	s.mu.Lock()
	s.forwards = append(s.forwards, f)
	s.mu.Unlock()
	go func() {
		defer crashreport.Recover()
		s.acceptPort(f)
	}()
	go func() {
		defer crashreport.Recover()
		s.watchPort(f, wanted)
		f.cancel()
		_ = f.listener.Close()
		s.mu.Lock()
		for i, other := range s.forwards {
			if other == f {
				s.forwards = append(s.forwards[:i:i], s.forwards[i+1:]...)
				break
			}
		}
		s.mu.Unlock()
		closed(f.Local)
	}()
	// Turned off while it was set up: it was not listed yet to be closed.
	if !s.On() {
		f.cancel()
		return nil, ErrOff
	}
	return f, nil
}

// listenLocal prefers the same port number, which pages that name their own
// address need, unless something here already answers on it.
func listenLocal(ctx context.Context, port int) (net.Listener, error) {
	if port >= 1024 {
		if conn, err := dialLocal(ctx, port); err == nil {
			_ = conn.Close()
		} else if listener, err := net.Listen("tcp", net.JoinHostPort("127.0.0.1", strconv.Itoa(port))); err == nil {
			return listener, nil
		}
	}
	return net.Listen("tcp", "127.0.0.1:0")
}

func (s *Service) acceptPort(f *Forward) {
	for {
		conn, err := f.listener.Accept()
		if err != nil {
			return
		}
		go func() {
			defer crashreport.Recover()
			defer conn.Close()
			stop := context.AfterFunc(f.ctx, func() { _ = conn.Close() })
			defer stop()
			// Browsers speak first. Connections that only look whether the port is
			// open, as the list of ports does all the time, stay on this machine.
			r := bufio.NewReader(conn)
			if _, err := r.Peek(1); err != nil {
				return
			}
			far, err := s.dialPort(f)
			if err != nil {
				return
			}
			egress.Pipe(far, buffered{conn, r})
		}()
	}
}

func (s *Service) dialPort(f *Forward) (net.Conn, error) {
	s.mu.Lock()
	open := s.open
	s.mu.Unlock()
	if open == nil {
		return nil, errors.New("no direct connection")
	}
	payload, err := json.Marshal(portRef{Chat: f.chat, Port: f.Port})
	if err != nil {
		return nil, err
	}
	ctx, cancel := context.WithTimeout(f.ctx, rpcTimeout)
	defer cancel()
	conn, err := dial(ctx, open, f.peer.NodeID)
	if err != nil {
		return nil, err
	}
	r := bufio.NewReader(conn)
	err = bounded(ctx, conn, func() error {
		if err := writeHeader(conn, request{Op: "port", Payload: payload}); err != nil {
			return err
		}
		var rep reply
		if err := readHeader(r, &rep); err != nil {
			return err
		}
		if rep.Error != "" {
			return &Refused{Reason: rep.Error}
		}
		return nil
	})
	if err != nil {
		if ctx.Err() == nil {
			_ = conn.Close()
		}
		return nil, err
	}
	return buffered{conn, r}, nil
}

// watchPort returns once the forward is of no more use: the page's server
// ended, that server cannot be reached or does not let this one in, or the
// user closed it.
func (s *Service) watchPort(f *Forward, wanted func(local int) bool) {
	tick := time.NewTicker(portCheckEvery)
	defer tick.Stop()
	for misses := 0; misses < portMisses; {
		ended := false
		select {
		case <-f.ctx.Done():
			return
		case <-f.nudge:
			ended = true
		case <-tick.C:
			if !wanted(f.Local) {
				return
			}
		}
		err := s.exchange(f.ctx, f.peer, "port", portRef{Chat: f.chat, Port: f.Port, Check: true}, nil, nil, 0, nil)
		switch {
		case err == nil:
			misses = 0
		case ended && isRefused(err):
			return
		default:
			misses++
		}
	}
}

// Forwards lists what the chat has open on other servers.
func (s *Service) Forwards(chat string) []*Forward {
	s.mu.Lock()
	defer s.mu.Unlock()
	var out []*Forward
	for _, f := range s.forwards {
		if f.chat == chat {
			out = append(out, f)
		}
	}
	return out
}

// CloseForward ends one forward, named by its port here or there.
func (s *Service) CloseForward(server, chat string, port int) bool {
	name := s.NameOf(server)
	for _, f := range s.Forwards(chat) {
		if strings.EqualFold(f.Server, name) && (f.Local == port || f.Port == port) {
			f.cancel()
			return true
		}
	}
	return false
}

// jobEnded looks at the chat's forwards at once, since the command that ended
// may have been what served them.
func (s *Service) jobEnded(chat string, peer cloudauth.Peer) {
	for _, f := range s.Forwards(chat) {
		if f.peer.ID == peer.ID {
			select {
			case f.nudge <- struct{}{}:
			default:
			}
		}
	}
}

func (s *Service) closeForwards(of func(*Forward) bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, f := range s.forwards {
		if of(f) {
			f.cancel()
		}
	}
}
