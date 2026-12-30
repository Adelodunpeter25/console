// Stop all: ends a session and every session below it, and holds them, so that
// neither a queued prompt nor a report starts one again by itself.
package run

import (
	"log/slog"
	"slices"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// StopAll returns the sessions that were working, those on other servers
// included. A question the user has not
// answered yet stays, and their answer continues that session.
func (s *Service) StopAll(sessionID string) ([]string, error) {
	ids, err := s.sessions.HoldFamily(sessionID)
	if err != nil {
		return nil, err
	}
	if len(ids) == 0 {
		return nil, ErrNoSession
	}
	stopped := []string{}
	// Every run first: ending what they left in the background can take longer.
	for _, id := range ids {
		if err := s.sessions.StopChildLaunch(id); err != nil {
			slog.Warn("record stopped launch failed", "session", id, "error", err)
		}
		hub := s.Hub(id)
		if hub != nil && openQuestions(s.savedQuestions(id)) > 0 && s.endToWait(id, hub) || s.abortRun(id, errRunAborted) {
			stopped = append(stopped, id)
		}
		// One whose folder was still being made has no run to end.
		s.sessions.PublishToStarters(id)
	}
	for _, id := range ids {
		if s.remote != nil {
			stopped = append(stopped, s.remote.StopAll(id)...)
		}
		s.stopDetached(id)
		s.refuseAsks(id, session.ChildStopped, "The user stopped that pilot before it read your message.")
	}
	// A session above this one is told about a child whose folder was being made.
	if header, err := s.sessions.HeaderIncludingDeleted(sessionID); err == nil && header != nil && header.ParentSessionID != nil {
		s.wakeIfIdle(*header.ParentSessionID)
	}
	return stopped, nil
}

// AwaySessions lists the sessions that these started on other servers.
func (s *Service) AwaySessions(sessionIDs ...string) []remote.AwayChild {
	if s.remote == nil {
		return nil
	}
	return s.remote.AwaySessions(sessionIDs...)
}

func (s *Service) held(sessionID string) bool {
	held, err := s.sessions.Held(sessionID)
	if err != nil {
		slog.Warn("read hold failed", "session", sessionID, "error", err)
	}
	return held
}

func (s *Service) release(sessionID string) {
	if err := s.sessions.ReleaseHold(sessionID); err != nil {
		slog.Warn("release hold failed", "session", sessionID, "error", err)
	}
}

// endsHold reports whether a prompt may start a held session again: the user
// just wrote it, or a session that is not held itself just sent it.
func (s *Service) endsHold(dto Prompt) bool {
	if dto.Synthetic || dto.queuedIn != "" {
		return false
	}
	return dto.Source == "" || dto.SenderSessionID != "" && !s.held(dto.SenderSessionID)
}

func (s *Service) passHold(sessionID string, dto Prompt) error {
	if !s.held(sessionID) {
		return nil
	}
	if !s.endsHold(dto) {
		return ErrActive
	}
	s.release(sessionID)
	return nil
}

// waitsInQueue reports whether text is queued already in a session that only the
// user can start again.
func (s *Service) waitsInQueue(sessionID, text string) bool {
	if !s.held(sessionID) && !s.needsAnswer(sessionID) {
		return false
	}
	queue, err := s.sessions.ListQueuedPrompts(sessionID)
	return err == nil && slices.ContainsFunc(queue, func(qp types.QueuedPrompt) bool { return qp.Source != "" && qp.Prompt == text })
}
