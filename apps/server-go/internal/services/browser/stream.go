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
}

func (s *tabStream) subscribe() chan ScreencastFrame {
	ch := make(chan ScreencastFrame, 2)
	s.mu.Lock()
	s.waiters[ch] = struct{}{}
	s.mu.Unlock()
	return ch
}

func (s *tabStream) unsubscribe(ch chan ScreencastFrame) {
	s.mu.Lock()
	delete(s.waiters, ch)
	s.mu.Unlock()
}

func (s *tabStream) viewers() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return len(s.waiters)
}

func (s *tabStream) broadcast(frame ScreencastFrame) {
	s.mu.Lock()
	targets := make([]chan ScreencastFrame, 0, len(s.waiters))
	for ch := range s.waiters {
		targets = append(targets, ch)
	}
	s.mu.Unlock()
	for _, ch := range targets {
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
// on the first viewer. The returned channel closes when the stream's
// context ends (tab closed or manager shutdown); callers must call the
// release func when done so the last viewer stops the stream.
func (m *Manager) SubscribeTabStream(ctx context.Context, sessionID, tabID string) (<-chan ScreencastFrame, func(), error) {
	entry, err := m.pickTab(sessionID, tabID)
	if err != nil {
		return nil, nil, err
	}
	stream, err := m.ensureStream(entry)
	if err != nil {
		return nil, nil, err
	}
	ch := stream.subscribe()
	released := false
	release := func() {
		if released {
			return
		}
		released = true
		stream.unsubscribe(ch)
		if stream.viewers() == 0 {
			m.stopStream(entry)
		}
	}
	_ = ctx
	return ch, release, nil
}

func (m *Manager) ensureStream(entry *tabEntry) (*tabStream, error) {
	entry.streamMu.Lock()
	if entry.stream != nil {
		s := entry.stream
		entry.streamMu.Unlock()
		return s, nil
	}
	entry.streamMu.Unlock()

	streamCtx, cancel := context.WithCancel(entry.ctx)
	stream := &tabStream{cancel: cancel, done: make(chan struct{}), waiters: map[chan ScreencastFrame]struct{}{}}
	if !m.setStreamIfAbsent(entry, stream) {
		cancel()
		entry.streamMu.Lock()
		s := entry.stream
		entry.streamMu.Unlock()
		return s, nil
	}
	go func() {
		defer close(stream.done)
		m.runScreencast(streamCtx, entry, stream)
	}()
	return stream, nil
}

func (m *Manager) setStreamIfAbsent(entry *tabEntry, stream *tabStream) bool {
	entry.streamMu.Lock()
	defer entry.streamMu.Unlock()
	if entry.stream != nil {
		return false
	}
	entry.stream = stream
	return true
}

func (m *Manager) stopStream(entry *tabEntry) {
	entry.streamMu.Lock()
	s := entry.stream
	entry.stream = nil
	entry.streamMu.Unlock()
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
