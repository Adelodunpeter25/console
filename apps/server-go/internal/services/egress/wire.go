package egress

import (
	"context"
	"errors"
	"io"
	"net"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

const (
	handshakeTimeout = 20 * time.Second
	drainGrace       = 30 * time.Second
	maxLine          = 512
)

// readLine reads byte by byte so nothing past the newline is consumed: the rest
// of the stream belongs to the tunnelled connection.
func readLine(r io.Reader) (string, error) {
	var b strings.Builder
	one := make([]byte, 1)
	for b.Len() < maxLine {
		if _, err := io.ReadFull(r, one); err != nil {
			return "", err
		}
		if one[0] == '\n' {
			return b.String(), nil
		}
		b.WriteByte(one[0])
	}
	return "", errors.New("line too long")
}

// readLineTimeout gives up on a silent peer. iroh streams ignore read deadlines
// and Close can wait behind a blocked read, so both happen off this goroutine.
func readLineTimeout(ctx context.Context, conn net.Conn) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, handshakeTimeout)
	defer cancel()
	type result struct {
		line string
		err  error
	}
	out := make(chan result, 1)
	go func() {
		defer crashreport.Recover()
		line, err := readLine(conn)
		out <- result{line, err}
	}()
	select {
	case r := <-out:
		return r.line, r.err
	case <-ctx.Done():
		go func() {
			defer crashreport.Recover()
			_ = conn.Close()
		}()
		return "", ctx.Err()
	}
}

// errRefused is the lender saying no, as opposed to not answering.
var errRefused = errors.New("refused")

type refusal struct{ reason string }

func (r refusal) Error() string { return r.reason }
func (r refusal) Unwrap() error { return errRefused }

func handshake(ctx context.Context, conn net.Conn, addr string) error {
	if _, err := io.WriteString(conn, addr+"\n"); err != nil {
		return err
	}
	reply, err := readLineTimeout(ctx, conn)
	if err != nil {
		return err
	}
	if reply != "OK" {
		return refusal{strings.TrimPrefix(reply, "ERR ")}
	}
	return nil
}

type halfCloser interface{ CloseWrite() error }

func closeWrite(c net.Conn) {
	switch v := c.(type) {
	case halfCloser:
		_ = v.CloseWrite()
	case interface{ HalfClose() error }:
		_ = v.HalfClose()
	}
}

// pipe copies both ways until both directions end, or one ends and the other
// does not drain in time.
func pipe(a, b net.Conn) {
	done := make(chan struct{}, 2)
	copyTo := func(dst, src net.Conn) {
		defer crashreport.Recover()
		_, _ = io.Copy(dst, src)
		closeWrite(dst)
		done <- struct{}{}
	}
	go copyTo(a, b)
	go copyTo(b, a)
	<-done
	select {
	case <-done:
	case <-time.After(drainGrace):
	}
	_ = a.Close()
	_ = b.Close()
}
