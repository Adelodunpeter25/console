// SSE helpers built on fasthttp's StreamWriter: fiber.Ctx must not be
// written from goroutines after the handler returns, so the stream body
// writer is the only valid output handle.
package routes

import (
	"bufio"
	"compress/gzip"
	"context"
	"errors"
	"fmt"
	"strconv"
	"sync"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/slowpath"
	"github.com/gofiber/fiber/v3"
)

// closing is closed once, when the server begins shutting down. Every stream
// handler selects on it so a long-lived SSE connection (the event bus, fs/git
// watches, run and script streams) returns instead of parking in its loop
// forever. Without it fasthttp's graceful shutdown waits for connections that
// can never go idle, and every restart pays the full shutdown timeout.
var (
	closing                 = make(chan struct{})
	closeOnce               sync.Once
	closingCtx, stopStreams = context.WithCancel(context.Background())
)

// CloseStreams ends every open SSE stream so the listener can drain. Exported
// for serve.Run, which calls it before asking Fiber to shut down.
func CloseStreams() { closeStreams() }

// closeStreams ends every open stream. Safe to call more than once.
func closeStreams() {
	closeOnce.Do(func() {
		close(closing)
		stopStreams()
	})
}

type sseStream struct {
	w *bufio.Writer
	// Set on a compressed stream: w feeds gz, which feeds out.
	gz    *gzip.Writer
	out   *bufio.Writer
	enc   *json.Encoder
	watch *slowpath.Watch
}

func (s *sseStream) frame() {
	if s.watch != nil {
		s.watch.Frame()
	}
}

// Send writes one frame and flushes it immediately. Low-rate streams
// (fs/git/ports/notifications/scripts) use this: one syscall per event is
// irrelevant at their rates and keeps delivery prompt.
func (s *sseStream) Send(event, data string) error {
	_, err := fmt.Fprintf(s.w, "event: %s\ndata: %s\n\n", event, data)
	if err != nil {
		return err
	}
	s.frame()
	return s.Flush()
}

// SendJSON encodes v straight into the stream buffer without flushing and
// without the intermediate []byte->string copy mustJSON makes. Callers on
// hot paths (run frames, one per model token) batch a Flush after draining
// what is already queued, so a burst of deltas costs one syscall, not one
// per delta.
func (s *sseStream) SendJSON(event string, v any) error {
	if _, err := s.w.WriteString("event: " + event + "\ndata: "); err != nil {
		return err
	}
	// Encode appends its own trailing newline; the second one terminates
	// the SSE frame.
	if err := s.enc.Encode(v); err != nil {
		return err
	}
	if _, err := s.w.WriteString("\n"); err != nil {
		return err
	}
	s.frame()
	return nil
}

// SendSeqJSON is SendJSON preceded by an SSE `id:` line carrying the hub
// sequence number. The run stream needs it: a client that reconnects passes
// its last id as ?since=, and the hub then replays only newer frames. Without
// the id there is no resume cursor at all, so every reconnect replays the whole
// buffer and the client has to dedupe the run's messages and tool calls.
//
// The other streams (fs/git/ports/notifications/scripts) have no hub and no
// sequence, so they stay on SendJSON.
func (s *sseStream) SendSeqJSON(event string, seq int64, v any) error {
	prefix := "id: " + strconv.FormatInt(seq, 10) + "\nevent: " + event + "\ndata: "
	if _, err := s.w.WriteString(prefix); err != nil {
		return err
	}
	if err := s.enc.Encode(v); err != nil {
		return err
	}
	if _, err := s.w.WriteString("\n"); err != nil {
		return err
	}
	s.frame()
	return nil
}

func (s *sseStream) Flush() error {
	start := time.Now()
	err := s.w.Flush()
	// Without its own flush gzip holds frames back until it has a full block.
	if err == nil && s.gz != nil {
		if err = s.gz.Flush(); err == nil {
			err = s.out.Flush()
		}
	}
	if s.watch != nil {
		s.watch.Write(time.Since(start))
	}
	return err
}

// Done is closed when the server starts shutting down; stream loops select on
// it to return promptly instead of holding the connection open.
func (s *sseStream) Done() <-chan struct{} { return closing }

// Context is cancelled when the server starts shutting down, for stream
// helpers that take a context rather than a channel.
func (s *sseStream) Context() context.Context { return closingCtx }

// pingHeader names the seconds between heartbeats: a client may ask for a
// shorter gap than the default, and the answer says what it will get. A client
// that hears nothing back is talking to a server without this and must allow
// for the default.
const pingHeader = "X-Ping-Seconds"

const (
	defaultPing = 15 * time.Second
	minPing     = 5 * time.Second
)

func negotiatePing(c fiber.Ctx) time.Duration {
	seconds, err := strconv.Atoi(c.Get(pingHeader))
	if err != nil {
		return defaultPing
	}
	ping := min(max(time.Duration(seconds)*time.Second, minPing), defaultPing)
	c.Set(pingHeader, strconv.Itoa(int(ping/time.Second)))
	return ping
}

// Ping writes an SSE comment heartbeat and flushes it. Heartbeats are not
// data frames; counting them made idle streams look slow.
func (s *sseStream) Ping() error {
	if _, err := s.w.WriteString(": ping\n\n"); err != nil {
		return err
	}
	return s.Flush()
}

// streamSSE sets SSE headers and runs fn inside the response stream writer;
// fn must exit when Send reports an error (client gone).
func streamSSE(c fiber.Ctx, fn func(*sseStream)) error {
	return streamSSEFrom(c, slowpath.SourceOutbound, fn)
}

// streamSSEFrom tags a stream with a fixed source for slow-path reports.
func streamSSEFrom(c fiber.Ctx, source slowpath.Source, fn func(*sseStream)) error {
	c.Set("Content-Type", "text/event-stream")
	c.Set("Cache-Control", "no-cache")
	c.Set("Connection", "keep-alive")
	c.Set("X-Accel-Buffering", "no")
	compressed := compressStream(c, source)
	if compressed {
		c.Set("Content-Encoding", "gzip")
	}
	c.RequestCtx().SetBodyStreamWriter(func(w *bufio.Writer) {
		watch := slowpath.Begin()
		defer watch.Finish(source, "outbound-stream")
		sse := &sseStream{w: w, watch: watch}
		if compressed {
			sse.out = w
			sse.gz = gzip.NewWriter(w)
			sse.w = bufio.NewWriter(sse.gz)
			defer func() {
				_ = sse.w.Flush()
				_ = sse.gz.Close()
			}()
		}
		sse.enc = json.NewEncoder(sse.w)
		fn(sse)
	})
	return nil
}

// compressStream limits gzip to the streams that carry real traffic: each
// compressor holds about 0.8 MB for as long as its stream is open, which the
// mostly silent watches would never earn back.
func compressStream(c fiber.Ctx, source slowpath.Source) bool {
	if source != slowpath.SourceRun && source != slowpath.SourceEventBus {
		return false
	}
	c.Vary("Accept-Encoding")
	// A missing header counts as "anything goes" to AcceptsEncodings.
	return c.Get("Accept-Encoding") != "" && c.AcceptsEncodings("gzip") == "gzip"
}

func mustJSON(v any) string {
	b, err := json.Marshal(v)
	if err != nil {
		return "{}"
	}
	return string(b)
}

func errorsAs(err error, target any) bool {
	return errors.As(err, target)
}
