package browser

import (
	"context"
	"log/slog"
	"sync"
	"time"

	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/chromedp"
)

// ScreencastFrame is one JPEG frame from a tab's live stream.
type ScreencastFrame struct {
	Data []byte
}

const (
	screencastWidth   = 1280
	screencastHeight  = 800
	screencastQuality = 40
)

// tabStream is one tab's running screencast. It starts when the first
// viewer subscribes and stops when the last leaves, so an unwatched tab
// costs nothing.
type tabStream struct {
	cancel  context.CancelFunc
	done    chan struct{}
	mu      sync.Mutex
	waiters map[chan ScreencastFrame]struct{}
	last    *ScreencastFrame
	closed  bool
}

// subscribe reports false when the stream has already ended.
func (s *tabStream) subscribe() (chan ScreencastFrame, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.closed {
		return nil, false
	}
	ch := make(chan ScreencastFrame, 2)
	// Chromium sends nothing while a page is still, so a late viewer needs
	// the previous frame to have anything to show.
	if s.last != nil {
		ch <- *s.last
	}
	s.waiters[ch] = struct{}{}
	return ch, true
}

// unsubscribe returns the number of viewers left.
func (s *tabStream) unsubscribe(ch chan ScreencastFrame) int {
	s.mu.Lock()
	defer s.mu.Unlock()
	delete(s.waiters, ch)
	return len(s.waiters)
}

// finish closes every viewer's channel so they reconnect instead of
// waiting on a stream that has ended.
func (s *tabStream) finish() {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.closed = true
	for ch := range s.waiters {
		close(ch)
		delete(s.waiters, ch)
	}
}

func (s *tabStream) broadcast(frame ScreencastFrame) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.last = &frame
	for ch := range s.waiters {
		select {
		case ch <- frame:
		default:
			// A viewer that cannot keep up drops frames rather than
			// stalling the stream for everyone else.
			select {
			case <-ch:
			default:
			}
			select {
			case ch <- frame:
			default:
			}
		}
	}
}

// SubscribeTabStream attaches a viewer to a tab's screencast, starting it
// on the first viewer. The returned channel closes when the stream ends
// (tab closed, screencast failure or manager shutdown); callers must call
// the release func when done so the last viewer stops the stream.
func (m *Manager) SubscribeTabStream(ctx context.Context, sessionID, tabID string) (<-chan ScreencastFrame, func(), error) {
	entry, err := m.watchedTab(sessionID, tabID)
	if err != nil {
		return nil, nil, err
	}
	// Starting a screencast brings its tab to the front.
	m.mu.Lock()
	if st := m.sessions[sessionID]; st != nil {
		st.frontID = ""
	}
	m.mu.Unlock()
	entry.streamMu.Lock()
	defer entry.streamMu.Unlock()
	var ch chan ScreencastFrame
	joined := false
	if entry.stream != nil {
		ch, joined = entry.stream.subscribe()
	}
	if !joined {
		streamCtx, cancel := context.WithCancel(entry.ctx)
		started := &tabStream{cancel: cancel, done: make(chan struct{}), waiters: map[chan ScreencastFrame]struct{}{}}
		ch, _ = started.subscribe()
		entry.stream = started
		go func() {
			defer close(started.done)
			defer started.finish()
			defer cancel()
			m.runScreencast(streamCtx, entry, started)
		}()
	}
	stream := entry.stream
	var once sync.Once
	release := func() {
		once.Do(func() {
			entry.streamMu.Lock()
			defer entry.streamMu.Unlock()
			if stream.unsubscribe(ch) == 0 && entry.stream == stream {
				entry.stopStreamLocked()
			}
		})
	}
	_ = ctx
	return ch, release, nil
}

func (m *Manager) stopStream(entry *tabEntry) {
	entry.streamMu.Lock()
	defer entry.streamMu.Unlock()
	entry.stopStreamLocked()
}

// stopStreamLocked waits with streamMu held: a new screencast started on the
// same tab before the old one stops would be killed by the old one's stop.
func (e *tabEntry) stopStreamLocked() {
	s := e.stream
	e.stream = nil
	if s == nil {
		return
	}
	s.cancel()
	<-s.done
}

func (m *Manager) runScreencast(ctx context.Context, entry *tabEntry, stream *tabStream) {
	events := chromedp.Events(ctx, page.ScreencastFrame)
	quality := int64(screencastQuality)
	sendLast := true
	startErr := chromedp.Do(ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
		if _, err := cdp.Call(c, t, page.BringToFront, cdp.Empty{}); err != nil {
			return err
		}
		_, err := cdp.Call(c, t, page.StartScreencast, page.StartScreencastParams{
			Format:            page.StartScreencastFormatJpeg,
			Quality:           &quality,
			MaxWidth:          screencastWidth,
			MaxHeight:         screencastHeight,
			MaxFramesInFlight: 2,
			SendLastFrame:     &sendLast,
		})
		return err
	}))
	if startErr != nil {
		if ctx.Err() == nil {
			slog.Warn("browser screencast start failed", "tab", entry.id, "error", startErr)
		}
		return
	}
	defer func() {
		stopCtx, stopCancel := context.WithTimeout(context.WithoutCancel(ctx), 2*time.Second)
		defer stopCancel()
		_ = chromedp.Do(stopCtx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
			_, err := cdp.Call(c, t, page.StopScreencast, cdp.Empty{})
			return err
		}))
	}()
	for ev, err := range events {
		if err != nil {
			return
		}
		if ev.Metadata != nil {
			entry.setViewSize(ev.Metadata.DeviceWidth, ev.Metadata.DeviceHeight)
		}
		frame := ScreencastFrame{Data: append([]byte(nil), ev.Data...)}
		stream.broadcast(frame)
		ackCtx, ackCancel := context.WithTimeout(ctx, 2*time.Second)
		_ = chromedp.Do(ackCtx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
			_, err := cdp.Call(c, t, page.ScreencastFrameAck, page.ScreencastFrameAckParams{SessionID: ev.SessionID})
			return err
		}))
		ackCancel()
	}
}
