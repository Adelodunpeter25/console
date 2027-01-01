package run

import (
	"errors"
	"fmt"
	"log/slog"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// PromptSession is promptSession for callers outside the package (tests and
// any other service that needs the same start-or-queue behaviour).
func (s *Service) PromptSession(sessionID, text, source, sourceProvider, modelID, provider, approval, thinking string) (bool, error) {
	return s.promptSession(sessionID, text, source, sourceProvider, modelID, provider, approval, thinking)
}

// promptSession delivers a follow-up prompt to an existing session on behalf
// of the console kernel. An idle session starts a run now; a busy one gets
// the prompt staged so it runs when the current run settles.
//
// A busy session queues the prompt behind any the user already staged.
func (s *Service) promptSession(sessionID, text, source, sourceProvider, modelID, provider, approval, thinking string) (queued bool, err error) {
	return s.promptSessionWithSource(sessionID, text, source, sourceProvider, modelID, provider, approval, thinking)
}

func (s *Service) promptSessionWithSource(sessionID, text, source, sourceProvider, modelID, provider, approval, thinking string) (queued bool, err error) {
	return s.deliverPrompt(sessionID, Prompt{Text: text, Source: source, SourceProvider: sourceProvider, ModelID: modelID, Provider: provider, ApprovalMode: approval, Thinking: thinking})
}

func (s *Service) promptFromSession(sessionID, text, source, sourceProvider, sender, messageID, modelID, provider, approval, thinking string) (queued bool, err error) {
	return s.deliverPrompt(sessionID, Prompt{ClientMessageID: messageID, Text: text, Source: source, SourceProvider: sourceProvider, SenderSessionID: sender, ModelID: modelID, Provider: provider, ApprovalMode: approval, Thinking: thinking})
}

func (s *Service) deliverPrompt(sessionID string, dto Prompt) (queued bool, err error) {
	if launch := services.WorktreeLaunches.Get(sessionID); launch != nil && session.PilotEnabled() {
		if launch.State == services.LaunchFailed {
			return false, fmt.Errorf("session %q could not start: %s", sessionID, launch.Error)
		}
		// Its folder is still being made; the launch starts what is queued.
		if _, err := s.QueuePrompt(sessionID, dto); err != nil {
			return false, mapPromptErr(sessionID, err)
		}
		if services.WorktreeLaunches.Get(sessionID) != nil {
			return true, nil
		}
		started, err := s.startStagedIfIdle(sessionID)
		if err != nil {
			s.unqueue(sessionID, dto.ClientMessageID)
		}
		return !started, err
	}
	if !s.IsActive(sessionID) {
		_, err := s.StartRun(sessionID, dto)
		if err == nil {
			return false, nil
		}
		if !errors.Is(err, ErrActive) {
			return false, mapPromptErr(sessionID, err)
		}
		// A run started between the check and StartRun; fall through to queue.
	}

	if _, err := s.QueuePrompt(sessionID, dto); err != nil {
		return false, mapPromptErr(sessionID, err)
	}
	// The run may have settled between the check and the staging; start the
	// prompt now rather than leave it unseen until the next run.
	started, err := s.startStagedIfIdle(sessionID)
	if err != nil {
		s.unqueue(sessionID, dto.ClientMessageID)
		return false, mapPromptErr(sessionID, err)
	}
	return !started, nil
}

// unqueue takes a message from another pilot back out of the queue, once its
// sender is told that it was not delivered.
func (s *Service) unqueue(sessionID, messageID string) {
	if !session.IsAsk(messageID) {
		return
	}
	queue, err := s.sessions.ListQueuedPrompts(sessionID)
	if err != nil {
		slog.Warn("read queue failed", "session", sessionID, "error", err)
		return
	}
	for _, qp := range queue {
		if qp.ClientMessageID != messageID {
			continue
		}
		if _, err := s.sessions.DeleteQueuedPrompt(sessionID, qp.ID); err != nil {
			slog.Warn("remove queued message failed", "session", sessionID, "error", err)
		}
		s.broadcastQueue(sessionID, false)
	}
}

// Send delivers a prompt to a chat in whatever state it is: it starts a run, or
// queues the prompt, which then joins a pilot's running turn. It returns the
// queued prompt, or nil when a run started.
func (s *Service) Send(sessionID string, dto Prompt) (*types.QueuedPrompt, error) {
	send := func() (*types.QueuedPrompt, error) {
		if _, err := s.StartRun(sessionID, dto); !errors.Is(err, ErrActive) {
			return nil, err
		}
		queued, err := s.QueuePrompt(sessionID, dto)
		if err != nil {
			return nil, err
		}
		// The run may have ended between the two.
		if started, err := s.startStagedIfIdle(sessionID); err != nil || started {
			return nil, err
		}
		return queued, nil
	}
	if dto.ClientMessageID == "" {
		return send()
	}
	sent, _, err := s.sendOnce(sessionID, dto.ClientMessageID, func(sent *clientSend) error {
		queued, err := send()
		sent.queued = queued
		return err
	})
	if err != nil {
		return nil, err
	}
	return sent.queued, nil
}

func mapPromptErr(sessionID string, err error) error {
	if errors.Is(err, ErrNoSession) {
		// %w keeps the sentinel so automation fires can tell a deleted
		// session (permanent) from a transient failure.
		return fmt.Errorf("session %q not found: %w", sessionID, ErrNoSession)
	}
	return err
}

// consoleQueued reports the prompt staged for a session, for the console kernel.
func (s *Service) consoleQueued(sessionID string) (prompt, createdAt string, ok bool, err error) {
	stored, err := s.sessions.GetQueuedPrompt(sessionID)
	if err != nil || stored == nil {
		return "", "", false, err
	}
	return stored.Prompt, stored.CreatedAt, true, nil
}

// abortAndClear stops a session's run and discards any prompt staged behind it,
// matching POST /api/sessions/:id/abort. Cancelling alone is not enough: a
// cancelled run drains a staged prompt as its next turn, so the session would
// start working again right after being stopped.
func (s *Service) abortAndClear(sessionID string) bool {
	if !s.Abort(sessionID) {
		return false
	}
	_, _ = s.ClearQueuedPrompt(sessionID)
	return true
}

// stopFromSession is console.session.abort. With the Pilot experiment on it is
// the user's own Stop, which leaves the queue alone.
func (s *Service) stopFromSession(sessionID string) bool {
	if session.PilotEnabled() {
		return s.Abort(sessionID)
	}
	return s.abortAndClear(sessionID)
}

// AbortAndClear is abortAndClear for callers outside the package.
func (s *Service) AbortAndClear(sessionID string) bool { return s.abortAndClear(sessionID) }
