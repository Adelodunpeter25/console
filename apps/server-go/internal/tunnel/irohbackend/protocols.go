//go:build (linux && (amd64 || arm64)) || (darwin && (amd64 || arm64)) || (windows && amd64)

package irohbackend

import (
	"errors"
	"net"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	iroh "github.com/Adelodunpeter25/iroh-go"
)

const connectTimeout = 15 * time.Second

// Open starts a stream to another endpoint on one of the extra protocols,
// reusing the connection to that node while it lasts.
func (m *Manager) Open(nodeID, alpn string) (net.Conn, error) {
	key := alpn + "/" + nodeID
	// A page load asks for many streams at once; they should share one dial.
	// The lock is per server, so one that is asleep does not hold up the rest.
	lock, _ := m.dialMu.LoadOrStore(key, &sync.Mutex{})
	lock.(*sync.Mutex).Lock()
	defer lock.(*sync.Mutex).Unlock()
	m.mu.Lock()
	conn, endpoint := m.dialed[key], m.endpoint
	closed := m.closed
	m.mu.Unlock()
	if endpoint == nil || closed {
		return nil, errors.New("iroh: endpoint is not running")
	}
	if conn != nil {
		if stream, err := conn.OpenBi(); err == nil {
			return newStreamConn(stream.Recv(), stream.Send()), nil
		}
	}
	conn, err := connect(endpoint, nodeID, alpn)
	if err != nil {
		return nil, err
	}
	m.mu.Lock()
	if m.dialed == nil {
		m.dialed = map[string]*iroh.Connection{}
	}
	m.dialed[key] = conn
	m.mu.Unlock()
	stream, err := conn.OpenBi()
	if err != nil {
		return nil, iroh.As(err)
	}
	return newStreamConn(stream.Recv(), stream.Send()), nil
}

// connect bounds the FFI dial, which has no cancellation of its own.
func connect(endpoint *iroh.Endpoint, nodeID, alpn string) (*iroh.Connection, error) {
	id, err := iroh.EndpointIdFromString(nodeID)
	if err != nil {
		return nil, iroh.As(err)
	}
	type result struct {
		conn *iroh.Connection
		err  error
	}
	out := make(chan result, 1)
	go func() {
		defer crashreport.Recover()
		conn, err := endpoint.Connect(iroh.NewEndpointAddr(id, nil, nil), []byte(alpn))
		out <- result{conn, iroh.As(err)}
	}()
	select {
	case r := <-out:
		return r.conn, r.err
	case <-time.After(connectTimeout):
		return nil, errors.New("iroh: timed out connecting")
	}
}
