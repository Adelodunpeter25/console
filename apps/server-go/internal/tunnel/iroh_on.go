//go:build (linux && (amd64 || arm64)) || (darwin && (amd64 || arm64)) || (windows && amd64)

package tunnel

import (
	"context"
	"net"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/tunnel/irohbackend"
)

// IrohAvailable reports whether this platform has the iroh backend.
const IrohAvailable = true

// StartIroh serves target over an iroh endpoint and returns its closer.
func StartIroh(dir, target string, peers []Protocol, onReady func(nodeID string, open Opener)) (func(), error) {
	protocols := make(map[string]func(string, net.Conn), len(peers))
	for _, p := range peers {
		protocols[p.ALPN] = p.Serve
	}
	m := &irohbackend.Manager{Dir: dir, Target: target, Protocols: protocols}
	errc := make(chan error, 1)
	ready := make(chan struct{})
	m.OnReady = func(id string) {
		close(ready)
		if onReady != nil {
			onReady(id, m.Open)
		}
	}
	go func() {
		defer crashreport.Recover()
		errc <- m.Start(context.Background())
	}()
	select {
	case <-ready:
		return m.Close, nil
	case err := <-errc:
		return func() {}, err
	}
}

func irohInfo(dir string) (Info, bool) {
	info, ok := irohbackend.ReadInfo(dir)
	return Info{NodeID: info.NodeID, Ready: ok}, ok
}
