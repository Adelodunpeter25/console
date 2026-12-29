//go:build linux || darwin

package computer

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"sync"
	"time"
)

const (
	// lagLimit is how long one viewer may hold up the others before it skips to
	// the next key frame. The wait itself is wanted: it is what makes libvoxl
	// lower its bitrate for a slow connection.
	lagLimit = 2 * time.Second
	// keyFrameGap spaces the captures started for viewers that lost their place.
	keyFrameGap = 3 * time.Second
)

// Service shares one desktop capture between all viewers.
type Service struct {
	// sendMu keeps the messages of an old and a new capture in order. It is
	// taken before mu, and never while mu is held.
	sendMu sync.Mutex

	mu         sync.Mutex
	displayMgr *displayManager
	cfg        voxlConfig
	viewers    map[*Viewer]struct{}
	// libvoxl makes a key frame only when a capture starts, so a viewer that
	// needs one gets a second capture: next replaces cur at its first key frame.
	cur, next     *capture
	nextStarted   time.Time
	nextTimer     *time.Timer
	noClipboard   bool
	lastClipboard *string
	closed        bool
	stopping      sync.WaitGroup
}

var (
	defaultService *Service
	once           sync.Once
)

// Default returns the singleton computer service instance.
func Default() *Service {
	once.Do(func() {
		defaultService = New()
	})
	return defaultService
}

// New creates a new Computer streaming service.
func New() *Service {
	return &Service{
		displayMgr: newDisplayManager(),
		viewers:    make(map[*Viewer]struct{}),
	}
}

// Subscribe attaches a viewer to receive desktop video frames and clipboard text.
// If the capture is not active, it prepares the display and starts it.
// saver asks for a low bitrate for a metered or slow connection. All viewers
// share one capture, so the first one to connect decides.
func (s *Service) Subscribe(ctx context.Context, saver bool) (*Viewer, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.closed {
		return nil, errors.New("computer: shutting down")
	}

	if len(s.viewers) == 0 {
		display, err := s.displayMgr.EnsureDisplay(ctx)
		if err != nil {
			return nil, fmt.Errorf("computer: failed to prepare display: %w", err)
		}
		s.cfg = voxlConfig{
			Display:      display,
			Preset:       "ultrafast",
			FPS:          60,
			MaxKbps:      30000,
			MinKbps:      2000,
			EnableResize: true,
		}
		if saver {
			s.cfg.FPS, s.cfg.MaxKbps, s.cfg.MinKbps = 15, 1500, 300
		}
	}
	if err := s.renewLocked(0); err != nil {
		return nil, fmt.Errorf("computer: failed to start capture: %w", err)
	}

	v := &Viewer{Messages: make(chan Message, 2), Done: make(chan struct{}), svc: s, needKey: true}
	if s.lastClipboard != nil {
		v.Messages <- Message{Clipboard: *s.lastClipboard}
	}
	s.viewers[v] = struct{}{}
	return v, nil
}

// Close detaches the viewer. The capture stops with the last one; the display
// and desktop session stay alive, so apps survive a client disconnect and a
// later viewer finds the same desktop.
func (v *Viewer) Close() {
	v.svc.mu.Lock()
	defer v.svc.mu.Unlock()
	v.svc.dropLocked(v)
}

// Send handles one message from the viewer.
func (v *Viewer) Send(in Input) {
	s := v.svc
	s.mu.Lock()
	if _, ok := s.viewers[v]; !ok {
		s.mu.Unlock()
		return
	}
	c := s.cur
	if c == nil {
		c = s.next
	}
	switch {
	case in.Type == "keyframe":
		v.needKey = true
		if err := s.renewLocked(keyFrameGap); err != nil {
			slog.Error("computer: failed to restart capture", "err", err)
		}
		c = nil
	case in.Type == "clipboard" && s.noClipboard:
		// The old three-argument libvoxl has no clipboard; clear the browser's
		// optimistic copy immediately.
		select {
		case v.Messages <- Message{}:
		default:
		}
		c = nil
	}
	s.mu.Unlock()

	// Browsers count 120 per wheel notch, libvoxl one.
	if in.Wheel >= 120 || in.Wheel <= -120 {
		in.Wheel /= 120
	}
	if c != nil {
		c.send(in)
	}
}

// Close stops the capture and the display manager.
func (s *Service) Close() {
	s.mu.Lock()
	s.closed = true
	for v := range s.viewers {
		s.dropLocked(v)
	}
	s.mu.Unlock()
	s.stopping.Wait()
	s.displayMgr.Close()
}

func (s *Service) dropLocked(v *Viewer) {
	if _, ok := s.viewers[v]; !ok {
		return
	}
	delete(s.viewers, v)
	close(v.Done)
	if len(s.viewers) > 0 {
		return
	}
	s.stopLocked(s.cur)
	s.stopLocked(s.next)
	s.cur, s.next = nil, nil
	s.stopTimerLocked()
}

func (s *Service) stopTimerLocked() {
	if s.nextTimer != nil {
		s.nextTimer.Stop()
		s.nextTimer = nil
	}
}

func (s *Service) stopLocked(c *capture) {
	if c == nil {
		return
	}
	s.stopping.Add(1)
	go func() {
		defer s.stopping.Done()
		c.close()
	}()
}

// renewLocked starts the capture whose key frame waiting viewers continue
// from, no sooner than gap after the last one.
func (s *Service) renewLocked(gap time.Duration) error {
	if s.next != nil {
		return nil
	}
	if wait := gap - time.Since(s.nextStarted); wait > 0 {
		if s.nextTimer == nil {
			var timer *time.Timer
			timer = time.AfterFunc(wait, func() {
				s.mu.Lock()
				defer s.mu.Unlock()
				if s.nextTimer != timer {
					return
				}
				s.nextTimer = nil
				if err := s.renewLocked(0); err != nil {
					slog.Error("computer: failed to restart capture", "err", err)
				}
			})
			s.nextTimer = timer
		}
		return nil
	}
	s.stopTimerLocked()
	c, err := startCapture(s.cfg)
	if err != nil {
		return err
	}
	s.next, s.nextStarted = c, time.Now()
	go s.pump(c)
	return nil
}

func (s *Service) pump(c *capture) {
	reason := c.read(func(kind byte, data []byte) {
		switch kind {
		case captureReady:
			s.mu.Lock()
			s.noClipboard = data[0] == 0
			s.mu.Unlock()
		case captureFrame:
			s.sendFrame(c, data)
		case captureClipboard:
			s.sendClipboard(c, string(data))
		}
	})

	s.mu.Lock()
	defer s.mu.Unlock()
	switch c {
	case s.cur:
		s.cur = nil
	case s.next:
		s.next = nil
	default:
		return
	}
	slog.Error("computer: capture ended", "err", reason)
	// Dropped viewers reconnect, which prepares the display again.
	for v := range s.viewers {
		if s.next == nil && (s.cur == nil || v.needKey) {
			s.dropLocked(v)
		}
	}
}

func (s *Service) sendFrame(c *capture, data []byte) {
	s.sendMu.Lock()
	defer s.sendMu.Unlock()

	key := len(data) > 1 && data[0] == 0x01 && data[1]&0x01 != 0
	s.mu.Lock()
	if key && c == s.next {
		s.stopLocked(s.cur)
		s.cur, s.next = c, nil
	}
	if c != s.cur {
		s.mu.Unlock()
		return
	}
	// H.264 deltas reference the frames before them, so a viewer gets every
	// frame in order or none until the next key frame.
	to := make([]*Viewer, 0, len(s.viewers))
	for v := range s.viewers {
		if key {
			v.needKey = false
		}
		if !v.needKey {
			to = append(to, v)
		} else if len(v.Messages) == 0 {
			if err := s.renewLocked(keyFrameGap); err != nil {
				slog.Error("computer: failed to restart capture", "err", err)
			}
		}
	}
	s.mu.Unlock()

	for _, v := range to {
		s.deliver(v, Message{Frame: data})
	}
}

func (s *Service) sendClipboard(c *capture, text string) {
	s.sendMu.Lock()
	defer s.sendMu.Unlock()

	s.mu.Lock()
	if c != s.cur && s.cur != nil {
		s.mu.Unlock()
		return
	}
	s.lastClipboard = &text
	to := make([]*Viewer, 0, len(s.viewers))
	for v := range s.viewers {
		to = append(to, v)
	}
	s.mu.Unlock()

	for _, v := range to {
		s.deliver(v, Message{Clipboard: text})
	}
}

// deliver queues m for v. A viewer that is alone may take as long as its
// connection allows; with others watching it is skipped after lagLimit.
func (s *Service) deliver(v *Viewer, m Message) {
	select {
	case v.Messages <- m:
		return
	default:
	}
	for {
		timer := time.NewTimer(lagLimit)
		select {
		case v.Messages <- m:
			timer.Stop()
			return
		case <-v.Done:
			timer.Stop()
			return
		case <-timer.C:
		}
		s.mu.Lock()
		skip := len(s.viewers) > 1
		if skip {
			v.needKey = true
		}
		s.mu.Unlock()
		if skip {
			return
		}
	}
}
