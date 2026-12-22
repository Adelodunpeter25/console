// Idempotent sends: a client that lost the response to a prompt sends it again
// with the same client message id, and gets the first send's outcome instead
// of a second run.
package run

import (
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// ErrAlreadySent reports a repeated prompt whose run is already over.
var ErrAlreadySent = errors.New("This prompt was already sent.")

const (
	// clientSendTTL is how long a send is remembered in memory. After that,
	// and after a restart, the stored user message or queue row still identifies a repeat.
	clientSendTTL = time.Hour
	clientSendMax = 2000
)

type clientSend struct {
	at    time.Time
	ready chan struct{}
	// Set before ready closes, read only after it.
	queued  *types.QueuedPrompt
	steered bool
	err     error
	// hub is the live run, nil once it settles; guarded by Service.mu.
	hub *Hub
}

// clientUserMessageID derives the stored user message's id from the client's
// id, so a repeat is recognised even after a server restart.
func clientUserMessageID(clientMessageID string) string {
	sum := sha256.Sum256([]byte(clientMessageID))
	return "msg_" + hex.EncodeToString(sum[:])[:32]
}

// sendOnce runs do for the first send with this client message id. A repeat
// waits for that first send and shares its result; repeated is then true. A
// failed send is forgotten, so trying again is a real new attempt.
func (s *Service) sendOnce(sessionID, clientMessageID string, do func(*clientSend) error) (send *clientSend, repeated bool, err error) {
	key := sessionID + "\x00" + clientMessageID
	s.mu.Lock()
	if prior, ok := s.sends[key]; ok {
		s.mu.Unlock()
		<-prior.ready
		return prior, true, prior.err
	}
	send = &clientSend{at: time.Now(), ready: make(chan struct{})}
	s.pruneSendsLocked()
	s.sends[key] = send
	s.mu.Unlock()

	defer func() {
		if send.err != nil {
			s.mu.Lock()
			delete(s.sends, key)
			s.mu.Unlock()
		}
		close(send.ready)
	}()
	// A panic in do must not leave repeats waiting on a send that looks fine.
	send.err = errors.New("send did not finish")
	exists, err := s.sessions.HasMessage(sessionID, clientUserMessageID(clientMessageID))
	if err != nil {
		send.err = err
		return send, false, err
	}
	if exists {
		send.err = nil
		return send, true, nil
	}
	// After a restart a prompt still waiting in the queue has no message yet.
	queue, err := s.sessions.ListQueuedPrompts(sessionID)
	if err != nil {
		send.err = err
		return send, false, err
	}
	for i := range queue {
		if queue[i].ClientMessageID == clientMessageID {
			send.queued = &queue[i]
			send.err = nil
			return send, true, nil
		}
	}
	send.err = do(send)
	return send, false, send.err
}

func (s *Service) pruneSendsLocked() {
	cutoff := time.Now().Add(-clientSendTTL)
	var oldest string
	var oldestAt time.Time
	for key, send := range s.sends {
		if send.at.Before(cutoff) {
			delete(s.sends, key)
			continue
		}
		if oldest == "" || send.at.Before(oldestAt) {
			oldest, oldestAt = key, send.at
		}
	}
	if len(s.sends) >= clientSendMax {
		delete(s.sends, oldest)
	}
}

// SendRun starts a run for a prompt a client sent. Repeating a prompt with the
// same client message id returns the run it started, or ErrAlreadySent when
// that run is over.
func (s *Service) SendRun(sessionID string, dto Prompt) (hub *Hub, repeated bool, err error) {
	if dto.ClientMessageID == "" {
		hub, err = s.StartRun(sessionID, dto)
		return hub, false, err
	}
	send, repeated, err := s.sendOnce(sessionID, dto.ClientMessageID, func(send *clientSend) error {
		started, err := s.StartRun(sessionID, dto)
		if err != nil {
			return err
		}
		s.mu.Lock()
		send.hub = started
		s.mu.Unlock()
		go func() {
			defer crashreport.Recover()
			<-started.Done()
			s.mu.Lock()
			send.hub = nil
			s.mu.Unlock()
		}()
		hub = started
		return nil
	})
	if err != nil || !repeated {
		return hub, repeated, err
	}
	s.mu.Lock()
	hub = send.hub
	s.mu.Unlock()
	if hub == nil {
		return nil, true, ErrAlreadySent
	}
	return hub, true, nil
}

// LaunchOnce runs launch, which creates the chat sessionID and starts its first
// prompt, unless that prompt already reached the chat; repeated is then true.
func (s *Service) LaunchOnce(sessionID, clientMessageID string, launch func() error) (repeated bool, err error) {
	if sessionID == "" || clientMessageID == "" {
		return false, launch()
	}
	_, repeated, err = s.sendOnce(sessionID, clientMessageID, func(*clientSend) error { return launch() })
	return repeated, err
}

// SendQueue is QueuePrompt for a client's send: a repeat returns the prompt
// the first send queued.
func (s *Service) SendQueue(sessionID string, dto Prompt) (*types.QueuedPrompt, error) {
	if dto.ClientMessageID == "" {
		return s.QueuePrompt(sessionID, dto)
	}
	send, _, err := s.sendOnce(sessionID, dto.ClientMessageID, func(send *clientSend) error {
		queued, err := s.QueuePrompt(sessionID, dto)
		send.queued = queued
		return err
	})
	if err != nil {
		return nil, err
	}
	if send.queued == nil {
		// Known only from the stored message (the server restarted since): it
		// has run, and the client just needs a success it can decode.
		return &types.QueuedPrompt{ID: clientUserMessageID(dto.ClientMessageID), SessionID: sessionID, Prompt: dto.Text}, nil
	}
	return send.queued, nil
}

// SendSteer is Steer for a client's send: a repeat does not pivot the run a
// second time.
func (s *Service) SendSteer(sessionID string, dto Prompt) (bool, error) {
	if dto.ClientMessageID == "" {
		return s.Steer(sessionID, dto)
	}
	send, repeated, err := s.sendOnce(sessionID, dto.ClientMessageID, func(send *clientSend) error {
		steered, err := s.Steer(sessionID, dto)
		send.steered = steered
		return err
	})
	if err != nil {
		return false, err
	}
	return send.steered || repeated, nil
}
