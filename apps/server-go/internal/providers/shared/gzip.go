package shared

import (
	"bytes"
	"compress/gzip"
	"sync/atomic"
)

const gzipMinBytes = 1024

// Gzip compresses a request body; small or failed bodies come back unchanged
// with ok=false so callers skip the Content-Encoding header.
func Gzip(raw []byte) (out []byte, ok bool) {
	if len(raw) < gzipMinBytes {
		return raw, false
	}
	var buf bytes.Buffer
	zw, err := gzip.NewWriterLevel(&buf, gzip.BestSpeed)
	if err != nil {
		return raw, false
	}
	if _, err := zw.Write(raw); err != nil {
		return raw, false
	}
	if err := zw.Close(); err != nil {
		return raw, false
	}
	return buf.Bytes(), true
}

// GzipGate lets a provider stop compressing for the rest of the process once
// its backend has rejected a gzip request body.
type GzipGate struct{ off atomic.Bool }

func (g *GzipGate) Encode(raw []byte) ([]byte, bool) {
	if g.off.Load() {
		return raw, false
	}
	return Gzip(raw)
}

func (g *GzipGate) Disable() { g.off.Store(true) }
