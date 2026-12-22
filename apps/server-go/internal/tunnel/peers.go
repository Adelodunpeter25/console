package tunnel

import "net"

// Protocol is an extra server-to-server protocol served on the iroh endpoint.
type Protocol struct {
	ALPN  string
	Serve func(nodeID string, conn net.Conn)
}

// Opener starts a stream on that protocol to another server.
type Opener func(nodeID string) (net.Conn, error)
