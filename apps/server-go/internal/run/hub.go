// Run event hub: broadcast to live subscribers with a bounded ring for
// ?since= replay. Extracted from run.go; the Service drives runs, the Hub
// only moves events.
package run

import (
	"crypto/rand"
	"encoding/hex"
	"log/slog"
	"sync"
	"sync/atomic"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

// Terminal outcomes broadcast when a run settles.
const (
	OutcomeDone    = "done"
	OutcomeAborted = "aborted"
)

// Frame is one sequenced hub event for attaching clients.
type Frame struct {
	Seq   int64
	Event loop.Event
}

// Hub broadcasts run events to live subscribers and keeps a bounded ring
// for ?since= replay. Each subscriber has its own unbounded queue drained
// by a pump goroutine, so a slow client never stalls the run and never
// silently loses frames. Only a client that falls
// subMaxBacklog frames behind — i.e. is effectively dead — is dropped.
type Hub struct {
	mu     sync.Mutex
	seq    int64
	base   int64 // seq before the first frame
	buf    []Frame
	subs   map[string]*subscriber
	closed bool
	done   chan struct{}
	// Outcome is set by Close: "done" or "aborted".
	Outcome string
	// lastAt is the last Broadcast time; the run watchdog uses it to spot
	// turns that went silent.
	lastAt time.Time
	// endsToWait is set when the run ends to wait for the user's answer.
	endsToWait atomic.Bool
}

// hubBuffer covers a few minutes of model deltas, so a client that was offline
// for that long resumes instead of reloading the chat. Frames point at data the
// run already holds, and replayed deltas are merged before they are sent.
const hubBuffer = 4000

// subMaxBacklog bounds one subscriber's pending queue. Far above any
// legitimate burst; reaching it means the client stopped reading.
const subMaxBacklog = 50000

type subscriber struct {
	mu      sync.Mutex
	queue   []Frame
	closing bool // no more frames; drain queue then close out
	stopped bool // unsubscribed; close out immediately
	wake    chan struct{}
	out     chan Frame
}

func newSubscriber() *subscriber {
	s := &subscriber{wake: make(chan struct{}, 1), out: make(chan Frame)}
	go func() {
		defer crashreport.Recover()
		s.pump()
	}()
	return s
}

func (s *subscriber) signal() {
	select {
	case s.wake <- struct{}{}:
	default:
	}
}

// push enqueues a frame; false when the backlog cap is exceeded.
func (s *subscriber) push(f Frame) bool {
	s.mu.Lock()
	if len(s.queue) >= subMaxBacklog {
		s.mu.Unlock()
		return false
	}
	s.queue = append(s.queue, f)
	s.mu.Unlock()
	s.signal()
	return true
}

// finish lets the pump deliver what is queued, then close out.
func (s *subscriber) finish() {
	s.mu.Lock()
	s.closing = true
	s.mu.Unlock()
	s.signal()
}

// stop closes out without delivering the remaining queue.
func (s *subscriber) stop() {
	s.mu.Lock()
	s.stopped = true
	s.queue = nil
	s.mu.Unlock()
	s.signal()
}

func (s *subscriber) pump() {
	defer close(s.out)
	for {
		s.mu.Lock()
		if s.stopped {
			s.mu.Unlock()
			return
		}
		if len(s.queue) == 0 {
			closing := s.closing
			s.mu.Unlock()
			if closing {
				return
			}
			<-s.wake
			continue
		}
		f := s.queue[0]
		s.queue[0] = Frame{}
		s.queue = s.queue[1:]
		if len(s.queue) == 0 {
			s.queue = s.queue[:0]
		}
		s.mu.Unlock()
		for sent := false; !sent; {
			select {
			case s.out <- f:
				sent = true
			case <-s.wake:
				s.mu.Lock()
				stopped := s.stopped
				s.mu.Unlock()
				if stopped {
					return
				}
			}
		}
	}
}

// NewHub creates a broadcast hub (exported for tests and attach flows).
func NewHub() *Hub {
	// Numbering starts at the wall clock, not at one: a cursor kept from an
	// earlier run is then always below this run's first frame and is answered
	// with a reset, instead of silently skipping that many frames.
	base := time.Now().UnixMicro()
	return &Hub{subs: map[string]*subscriber{}, done: make(chan struct{}), lastAt: time.Now(), seq: base, base: base}
}

// Broadcast assigns the next sequence number and delivers to subscribers.
func (h *Hub) Broadcast(event loop.Event) {
	h.mu.Lock()
	if h.closed {
		h.mu.Unlock()
		return
	}
	h.seq++
	h.lastAt = time.Now()
	frame := Frame{Seq: h.seq, Event: event}
	h.buf = append(h.buf, frame)
	if len(h.buf) > hubBuffer {
		excess := len(h.buf) - hubBuffer
		for i := 0; i < excess; i++ {
			h.buf[i] = Frame{}
		}
		h.buf = h.buf[excess:]
	}
	for id, sub := range h.subs {
		if !sub.push(frame) {
			slog.Warn("run hub: subscriber stopped reading, dropping", "sub", id)
			delete(h.subs, id)
			sub.stop()
		}
	}
	h.mu.Unlock()
}

// CanReplay reports whether the ring still holds every frame after since. Zero
// means from the run's start. Otherwise a cursor the ring cannot serve (frames
// evicted, or left over from another run) must be answered with a refetch
// instead of a silent hole.
func (h *Hub) CanReplay(since int64) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	if since == 0 {
		since = h.base
	}
	if since < h.base || since > h.seq {
		return false
	}
	return len(h.buf) == 0 || since >= h.buf[0].Seq-1
}

// HasAfter reports whether a frame newer than since was broadcast.
func (h *Hub) HasAfter(since int64) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.seq > since
}

// Subscribe registers a live subscriber. When since != nil the buffered
// frames newer than since are returned for replay first. On a closed hub a
// cursor still gets its replay, with a channel that is already closed.
func (h *Hub) Subscribe(since *int64) (id string, ch <-chan Frame, replay []Frame) {
	h.mu.Lock()
	defer h.mu.Unlock()
	if since != nil {
		for _, f := range h.buf {
			if f.Seq > *since {
				replay = append(replay, f)
			}
		}
	}
	if h.closed {
		if since == nil {
			return "", nil, nil
		}
		over := make(chan Frame)
		close(over)
		return "", over, replay
	}
	id = newSubID()
	sub := newSubscriber()
	h.subs[id] = sub
	return id, sub.out, replay
}

// Unsubscribe removes a subscriber and closes its channel.
func (h *Hub) Unsubscribe(id string) {
	h.mu.Lock()
	if sub, ok := h.subs[id]; ok {
		delete(h.subs, id)
		sub.stop()
	}
	h.mu.Unlock()
}

// Close terminates the hub with an outcome, waking settle waiters. Live
// subscribers still receive every queued frame (incl. sessionEnd) before
// their channel closes.
func (h *Hub) Close(outcome string) {
	h.mu.Lock()
	if h.closed {
		h.mu.Unlock()
		return
	}
	h.closed = true
	h.Outcome = outcome
	for id, sub := range h.subs {
		delete(h.subs, id)
		sub.finish()
	}
	close(h.done)
	h.mu.Unlock()
}

// Done closes when the run settles.
func (h *Hub) Done() <-chan struct{} { return h.done }

// IdleSince reports how long ago the last event was broadcast. The run
// watchdog uses it to spot turns that went silent.
func (h *Hub) IdleSince() time.Duration {
	h.mu.Lock()
	defer h.mu.Unlock()
	return time.Since(h.lastAt)
}

func newSubID() string {
	b := make([]byte, 8)
	if _, err := rand.Read(b); err != nil {
		panic(err)
	}
	return "sub_" + hex.EncodeToString(b)
}
