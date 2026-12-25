package shared

import (
	"context"
	"errors"
	"io"
	"net/http"
	"time"
)

// StreamIdleTimeout ends a model request that sends nothing at all for this
// long. Providers send keep-alives or reasoning events while a model thinks,
// so silence of this length is a dead connection.
var StreamIdleTimeout = 5 * time.Minute

// ErrStreamIdle reports a model connection that went silent.
var ErrStreamIdle = errors.New("The model stopped responding. Send the message again to retry.")

// ErrStreamCut reports a model reply that ended before its final event.
var ErrStreamCut = errors.New("The model's reply was cut off before it finished. Send the message again to retry.")

// StreamClient is for long-lived model turns: no overall timeout, but a silent
// connection ends after StreamIdleTimeout.
var StreamClient = &http.Client{Transport: idleTransport{Transport}}

type idleTransport struct{ next http.RoundTripper }

func (t idleTransport) RoundTrip(req *http.Request) (*http.Response, error) {
	ctx, cancel := context.WithCancelCause(req.Context())
	timer := time.AfterFunc(StreamIdleTimeout, func() { cancel(ErrStreamIdle) })
	resp, err := t.next.RoundTrip(req.WithContext(ctx))
	if err != nil {
		timer.Stop()
		if context.Cause(ctx) == ErrStreamIdle {
			err = ErrStreamIdle
		}
		cancel(nil)
		return nil, err
	}
	resp.Body = &idleBody{ReadCloser: resp.Body, ctx: ctx, cancel: cancel, timer: timer}
	return resp, nil
}

type idleBody struct {
	io.ReadCloser
	ctx    context.Context
	cancel context.CancelCauseFunc
	timer  *time.Timer
}

func (b *idleBody) Read(p []byte) (int, error) {
	n, err := b.ReadCloser.Read(p)
	if n > 0 {
		b.timer.Reset(StreamIdleTimeout)
	}
	if err != nil && err != io.EOF && context.Cause(b.ctx) == ErrStreamIdle {
		err = ErrStreamIdle
	}
	return n, err
}

func (b *idleBody) Close() error {
	b.timer.Stop()
	err := b.ReadCloser.Close()
	b.cancel(nil)
	return err
}
