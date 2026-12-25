package browser

import (
	"context"
	"errors"
	"log/slog"
	"sync"
	"time"

	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/chromedp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

// ScreencastFrame is one JPEG frame from a tab's live stream.
type ScreencastFrame struct {
	Data []byte
}

const (
	screencastWidth   = 1280
	screencastHeight  = 800
	screencastQuality = 40
	// minScreencastWidth keeps a floating card's picture readable.
	minScreencastWidth = 320
)

// tabStream is one tab's running screencast. It starts when the first
// viewer subscribes and stops when the last leaves, so an unwatched tab
// costs nothing.
type tabStream struct {
	ctx    context.Context
	cancel context.CancelFunc
	done   chan struct{}
	mu     sync.Mutex
	// waiters holds the picture width each viewer asked for.
	waiters map[chan ScreencastFrame]int64
	last    *ScreencastFrame
	closed  bool

	// castWidth is the width being recorded, 0 before the recording starts.
	castMu    sync.Mutex
	castWidth int64
}

// subscribe reports false when the stream has already ended.
func (s *tabStream) subscribe(width int64) (chan ScreencastFrame, bool) {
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
	s.waiters[ch] = width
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
// the release func when done so the last viewer stops the stream. width is how
// wide a picture the viewer needs, 0 for the full size. Viewers share one
// recording, so the widest need sets it.
func (m *Manager) SubscribeTabStream(ctx context.Context, sessionID, tabID string, width int) (<-chan ScreencastFrame, func(), error) {
	want := int64(screencastWidth)
	if width > 0 {
		want = min(max(int64(width), minScreencastWidth), screencastWidth)
	}
	entry, err := m.watchedTab(sessionID, tabID)
	if err != nil {
		return nil, nil, err
	}
	// Watching opens a tab that was closed for being idle. After a crash that
	// is the agent's choice: the page may be what brought the browser down.
	if entry.away == awayCrashed {
		return nil, nil, errors.New("the browser stopped; the agent opens it again when it needs it")
	}
	if entry.away != "" {
		old := entry
		var reopened bool
		if entry, reopened, err = m.reopenTab(ctx, sessionID, old); err != nil {
			return nil, nil, err
		}
		if reopened {
			go func() {
				defer crashreport.Recover()
				m.loadTab(context.Background(), sessionID, entry, old.url)
			}()
		}
	}
	m.mu.Lock()
	st := m.sessions[sessionID]
	if st == nil {
		m.mu.Unlock()
		return nil, nil, errors.New("this chat's browser was closed")
	}
	// Starting a screencast brings its tab to the front.
	st.frontID = ""
	st.viewers++
	m.mu.Unlock()
	entry.streamMu.Lock()
	defer entry.streamMu.Unlock()
	var ch chan ScreencastFrame
	joined := false
	if entry.stream != nil {
		ch, joined = entry.stream.subscribe(want)
	}
	if !joined {
		streamCtx, cancel := context.WithCancel(entry.ctx)
		started := &tabStream{ctx: streamCtx, cancel: cancel, done: make(chan struct{}), waiters: map[chan ScreencastFrame]int64{}}
		ch, _ = started.subscribe(want)
		entry.stream = started
		go func() {
			defer close(started.done)
			defer started.finish()
			defer cancel()
			m.runScreencast(streamCtx, entry, started)
		}()
	}
	stream := entry.stream
	if joined {
		go stream.fit()
	}
	var once sync.Once
	release := func() {
		once.Do(func() {
			m.mu.Lock()
			st.viewers--
			st.usedAt = time.Now()
			m.mu.Unlock()
			entry.streamMu.Lock()
			defer entry.streamMu.Unlock()
			if stream.unsubscribe(ch) > 0 {
				go stream.fit()
			} else if entry.stream == stream {
				entry.stopStreamLocked()
			}
		})
	}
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

// record makes the browser record at the width the viewers need. Only first
// starts it: frames sent before anyone listens are never acknowledged, and the
// browser stops sending after two of those.
func (s *tabStream) record(ctx context.Context, first bool) error {
	s.castMu.Lock()
	defer s.castMu.Unlock()
	var width int64
	s.mu.Lock()
	for _, w := range s.waiters {
		width = max(width, w)
	}
	s.mu.Unlock()
	if (s.castWidth == 0 && !first) || width == 0 || width == s.castWidth {
		return nil
	}
	quality := int64(screencastQuality)
	sendLast := true
	err := chromedp.Do(ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
		if !first {
			if _, err := cdp.Call(c, t, page.StopScreencast, cdp.Empty{}); err != nil {
				return err
			}
		}
		_, err := cdp.Call(c, t, page.StartScreencast, page.StartScreencastParams{
			Format:            page.StartScreencastFormatJpeg,
			Quality:           &quality,
			MaxWidth:          width,
			MaxHeight:         width * screencastHeight / screencastWidth,
			MaxFramesInFlight: 2,
			SendLastFrame:     &sendLast,
		})
		return err
	}))
	if err == nil {
		s.castWidth = width
	}
	return err
}

// fit changes the recording after a viewer came or left. If that fails the
// stream ends, and its viewers reconnect to a new one.
func (s *tabStream) fit() {
	defer crashreport.Recover()
	ctx, cancel := context.WithTimeout(s.ctx, inputTimeout)
	defer cancel()
	if s.record(ctx, false) != nil {
		s.cancel()
	}
}

func (m *Manager) runScreencast(ctx context.Context, entry *tabEntry, stream *tabStream) {
	events := chromedp.Events(ctx, page.ScreencastFrame)
	startErr := chromedp.Do(ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
		_, err := cdp.Call(c, t, page.BringToFront, cdp.Empty{})
		return err
	}))
	if startErr == nil {
		startErr = stream.record(ctx, true)
	}
	if startErr != nil {
		if ctx.Err() == nil {
			slog.Warn("browser screencast start failed", "tab", entry.id, "error", startErr)
		}
		return
	}
	defer func() {
		stream.castMu.Lock()
		defer stream.castMu.Unlock()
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
