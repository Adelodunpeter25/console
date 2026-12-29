package tunnel

import "net"

// Protocol is an extra server-to-server protocol served on the iroh endpoint.
type Protocol struct {
	ALPN  string
	Serve func(nodeID string, conn net.Conn)
}

// Opener starts a stream on one of those protocols to another server.
type Opener func(nodeID, alpn string) (net.Conn, error)

// For narrows the opener to one protocol.
func (o Opener) For(alpn string) func(nodeID string) (net.Conn, error) {
	return func(nodeID string) (net.Conn, error) { return o(nodeID, alpn) }
}
