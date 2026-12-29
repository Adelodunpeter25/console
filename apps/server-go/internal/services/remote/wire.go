package remote

import (
	"bufio"
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

// ALPN names the protocol on the iroh endpoint. Each stream carries one
// request and one reply: a length-prefixed JSON header, then Size raw bytes.
const ALPN = "console-remote/1"

const (
	// maxHeader bounds a JSON header; tool results with screenshots fit.
	maxHeader = 64 << 20
	// rpcTimeout bounds one exchange. Work that takes longer is polled for, so
	// a dead connection is noticed within this time.
	rpcTimeout = 45 * time.Second
	// longPoll is how long the target holds a request that waits for work.
	longPoll = 20 * time.Second
	// dialTimeout bounds connecting, so an offline server is noticed soon.
	dialTimeout = 10 * time.Second
)

type request struct {
	Op      string          `json:"op"`
	Payload json.RawMessage `json:"payload,omitempty"`
	// Size is the number of raw bytes after the header.
	Size int64 `json:"size,omitempty"`
}

type reply struct {
	Error   string          `json:"error,omitempty"`
	Payload json.RawMessage `json:"payload,omitempty"`
	Size    int64           `json:"size,omitempty"`
}

// Refused is the other server's own answer that it will not or cannot do
// something, as opposed to it not answering.
type Refused struct {
	Reason string
	// Offline is set when it is this server that says so, because the other one
	// did not answer.
	Offline bool
}

func (r *Refused) Error() string { return r.Reason }

func refusedf(format string, args ...any) error {
	return &Refused{Reason: fmt.Sprintf(format, args...)}
}

func offlinef(format string, args ...any) error {
	return &Refused{Reason: fmt.Sprintf(format, args...), Offline: true}
}

func isOffline(err error) bool {
	var r *Refused
	return errors.As(err, &r) && r.Offline
}

func isRefused(err error) bool {
	var r *Refused
	return errors.As(err, &r)
}

func writeHeader(w io.Writer, v any) error {
	raw, err := json.Marshal(v)
	if err != nil {
		return err
	}
	if len(raw) > maxHeader {
		return refusedf("the message is too large to send (%d MB)", len(raw)>>20)
	}
	buf := make([]byte, 4, 4+len(raw))
	binary.BigEndian.PutUint32(buf, uint32(len(raw)))
	_, err = w.Write(append(buf, raw...))
	return err
}

func readHeader(r io.Reader, v any) error {
	var size [4]byte
	if _, err := io.ReadFull(r, size[:]); err != nil {
		return err
	}
	n := binary.BigEndian.Uint32(size[:])
	if n > maxHeader {
		return errors.New("message header is too large")
	}
	// Grown as bytes arrive, so a false length cannot reserve the memory.
	raw, err := io.ReadAll(io.LimitReader(r, int64(n)))
	if err != nil {
		return err
	}
	if len(raw) != int(n) {
		return io.ErrUnexpectedEOF
	}
	return json.Unmarshal(raw, v)
}

// bounded runs fn, which reads or writes conn, and gives up when ctx ends.
// iroh streams ignore deadlines and Close can wait behind a blocked read, so
// both happen off this goroutine.
func bounded(ctx context.Context, conn net.Conn, fn func() error) error {
	done := make(chan error, 1)
	go func() {
		defer crashreport.Recover()
		done <- fn()
	}()
	select {
	case err := <-done:
		return err
	case <-ctx.Done():
		go func() {
			defer crashreport.Recover()
			_ = conn.Close()
		}()
		return ctx.Err()
	}
}

type opener = func(nodeID string) (net.Conn, error)

// dial opens a stream without outliving ctx; the FFI dial cannot be cancelled.
func dial(ctx context.Context, open opener, nodeID string) (net.Conn, error) {
	type result struct {
		conn net.Conn
		err  error
	}
	out := make(chan result, 1)
	go func() {
		defer crashreport.Recover()
		conn, err := open(nodeID)
		out <- result{conn, err}
	}()
	select {
	case r := <-out:
		return r.conn, r.err
	case <-ctx.Done():
		go func() {
			defer crashreport.Recover()
			if r := <-out; r.conn != nil {
				_ = r.conn.Close()
			}
		}()
		return nil, ctx.Err()
	}
}

// exchange is one round trip. body, when set, is sent after the request; sink,
// when set, receives the bytes after the reply. The time limit starts again
// whenever bytes move, since the length of a transfer depends on the link.
func exchange(ctx context.Context, open opener, nodeID, op string, in, out any, body io.Reader, size int64, sink io.Writer) error {
	payload, err := json.Marshal(in)
	if err != nil {
		return err
	}
	ctx, cancel := context.WithCancelCause(ctx)
	defer cancel(nil)
	stalled := time.AfterFunc(rpcTimeout, func() { cancel(context.DeadlineExceeded) })
	defer stalled.Stop()
	dialing, connected := context.WithTimeout(ctx, dialTimeout)
	conn, err := dial(dialing, open, nodeID)
	connected()
	if err != nil {
		return err
	}
	var rep reply
	stream := progress{conn, func() { stalled.Reset(rpcTimeout) }}
	err = bounded(ctx, conn, func() error {
		if err := writeHeader(stream, request{Op: op, Payload: payload, Size: size}); err != nil {
			return err
		}
		if body != nil {
			if _, err := io.CopyN(stream, body, size); err != nil {
				return err
			}
		}
		r := bufio.NewReader(stream)
		if err := readHeader(r, &rep); err != nil {
			return err
		}
		if rep.Error == "" && sink != nil {
			if _, err := io.CopyN(sink, r, rep.Size); err != nil {
				return err
			}
		}
		return nil
	})
	if ctx.Err() == nil {
		_ = conn.Close()
	} else {
		err = context.Cause(ctx)
	}
	if err != nil {
		return err
	}
	if rep.Error != "" {
		return &Refused{Reason: rep.Error}
	}
	if out == nil {
		return nil
	}
	return json.Unmarshal(rep.Payload, out)
}

// progress calls touched after every successful read or write.
type progress struct {
	io.ReadWriter
	touched func()
}

func (p progress) Read(b []byte) (int, error) {
	n, err := p.ReadWriter.Read(b)
	p.touched()
	return n, err
}

func (p progress) Write(b []byte) (int, error) {
	n, err := p.ReadWriter.Write(b)
	p.touched()
	return n, err
}
