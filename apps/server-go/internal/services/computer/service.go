//go:build linux || darwin

package computer

import (
	"context"
	"errors"
	"fmt"
	"sync"
)

// FrameHandler receives raw wire frames (16-byte header + H.264) to stream to viewers.
type FrameHandler func(kind uint32, data []byte)

// ClipboardHandler receives UTF-8 text copied on the desktop.
type ClipboardHandler func(text string)

// Service manages the active desktop capture session and input forwarding.
type Service struct {
	mu            sync.Mutex
	displayMgr    *displayManager
	session       *voxlSession
	subscribers   map[uint64]FrameHandler
	clipboards    map[uint64]ClipboardHandler
	nextSubID     uint64
	running       bool
	clipAvailable bool
	lastClipboard *string
	// lastKeyFrame is the newest IDR frame seen, replayed to a viewer that
	// joins or falls behind so it can resync without waiting for the encoder
	// to happen to emit one.
	lastKeyFrame []byte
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
		displayMgr:  newDisplayManager(),
		subscribers: make(map[uint64]FrameHandler),
		clipboards:  make(map[uint64]ClipboardHandler),
	}
}

// Subscribe attaches a viewer to receive desktop video frames and clipboard text.
// If the capture session is not active, it initializes the display and starts voxl.
func (s *Service) Subscribe(ctx context.Context, handler FrameHandler, clip ClipboardHandler) (func(), error) {
	s.mu.Lock()
	defer s.mu.Unlock()

	if !s.running {
		display, err := s.displayMgr.EnsureDisplay(ctx)
		if err != nil {
			return nil, fmt.Errorf("computer: failed to prepare display: %w", err)
		}

		sess, err := newVoxlSession(voxlConfig{
			Display:      display,
			Preset:       "ultrafast",
			FPS:          60,
			MaxKbps:      30000,
			MinKbps:      2000,
			EnableResize: true,
		})
		if err != nil {
			return nil, fmt.Errorf("computer: failed to create voxl session: %w", err)
		}

		err = sess.Start(func(kind uint32, data []byte) {
			s.mu.Lock()
			if isKeyFrame(data) {
				s.lastKeyFrame = append(s.lastKeyFrame[:0], data...)
			}
			subs := make([]FrameHandler, 0, len(s.subscribers))
			for _, h := range s.subscribers {
				subs = append(subs, h)
			}
			s.mu.Unlock()

			for _, sub := range subs {
				sub(kind, data)
			}
		}, func(text string) {
			s.mu.Lock()
			s.lastClipboard = &text
			clips := make([]ClipboardHandler, 0, len(s.clipboards))
			for _, h := range s.clipboards {
				clips = append(clips, h)
			}
			s.mu.Unlock()

			for _, clip := range clips {
				clip(text)
			}
		})
		if err != nil {
			sess.Close()
			return nil, fmt.Errorf("computer: failed to start voxl session: %w", err)
		}

		s.session = sess
		s.running = true
		s.clipAvailable = voxlClipboardSupported
	}

	id := s.nextSubID
	s.nextSubID++
	s.subscribers[id] = handler
	s.clipboards[id] = clip

	unsubscribe := func() {
		s.mu.Lock()
		defer s.mu.Unlock()
		delete(s.subscribers, id)
		delete(s.clipboards, id)
		if len(s.subscribers) == 0 && s.running {
			_ = s.session.Stop()
			s.session.Close()
			s.session = nil
			s.running = false
			// The display and desktop session stay alive: they belong to the
			// server, so apps survive a client disconnect and a later viewer
			// finds the same desktop.
		}
	}

	return unsubscribe, nil
}

// isKeyFrame reports whether a wire frame carries an IDR access unit. Frame
// layout matches the player: tag byte 0x01, then a flags byte whose low bit
// marks a key frame.
func isKeyFrame(data []byte) bool {
	return len(data) > 16 && data[0] == 0x01 && data[1]&0x01 != 0
}

// LastKeyFrame returns a copy of the newest key frame, or nil before the first
// one arrives. A viewer replays this so it can start decoding immediately
// instead of waiting for the encoder's next one.
func (s *Service) LastKeyFrame() []byte {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.lastKeyFrame == nil {
		return nil
	}
	return append([]byte(nil), s.lastKeyFrame...)
}

// SendMouse forwards mouse motion and button events to the desktop session.
func (s *Service) SendMouse(x, y int32, buttonMask uint32, wheel int32) error {
	s.mu.Lock()
	sess := s.session
	s.mu.Unlock()
	if sess == nil {
		return errors.New("computer: no active session")
	}
	return sess.SendMouse(x, y, buttonMask, wheel)
}

// SendKey forwards a keypress (keysym and down state) to the desktop session.
func (s *Service) SendKey(keysym uint32, down bool) error {
	s.mu.Lock()
	sess := s.session
	s.mu.Unlock()
	if sess == nil {
		return errors.New("computer: no active session")
	}
	return sess.SendKey(keysym, down)
}

// Resize requests a dynamic resolution change for the display.
func (s *Service) Resize(width, height uint32) error {
	s.mu.Lock()
	sess := s.session
	s.mu.Unlock()
	if sess == nil {
		return errors.New("computer: no active session")
	}
	return sess.Resize(width, height)
}

// ClipboardSupported reports whether the loaded libvoxl has the clipboard ABI.
// The arm64 macOS library on voxl-go main still uses the old three-argument start.
func (s *Service) ClipboardSupported() bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.clipAvailable
}

// HasClipboardLibrary reports whether the loaded libvoxl supports clipboard sync.
func HasClipboardLibrary() bool { return voxlClipboardSupported }

// LastClipboard returns the most recent text copied on the desktop, if any.
func (s *Service) LastClipboard() (string, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.lastClipboard == nil {
		return "", false
	}
	return *s.lastClipboard, true
}

// SetClipboard copies UTF-8 text from a viewer to the desktop clipboard.
func (s *Service) SetClipboard(text string) error {
	s.mu.Lock()
	sess := s.session
	s.mu.Unlock()
	if sess == nil {
		return errors.New("computer: no active session")
	}
	return sess.SetClipboard(text)
}

// Close gracefully stops the streaming service and display manager.
func (s *Service) Close() {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.session != nil {
		_ = s.session.Stop()
		s.session.Close()
		s.session = nil
	}
	s.running = false
	s.subscribers = make(map[uint64]FrameHandler)
	s.clipboards = make(map[uint64]ClipboardHandler)
	s.displayMgr.Close()
}
