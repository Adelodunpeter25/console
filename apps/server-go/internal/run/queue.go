// Queued prompts and steering: queue prompts that run, oldest first, as each
// turn settles; edit, fetch or discard them; and steer (halt the run, the
// steering prompt runs next).
package run

import (
	"errors"
	"log/slog"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// QueuePrompt adds the prompt to the back of the session's queue; queued
// prompts run oldest first as each turn settles. Returns ErrNoSession when
// the session does not exist.
func (s *Service) QueuePrompt(sessionID string, dto Prompt) (*types.QueuedPrompt, error) {
	queued, released, err := s.stageAndRelease(sessionID, dto, false)
	switch {
	case err != nil:
	case dto.Source == "" && s.waiting(sessionID):
		if _, err := s.answerFromQueue(sessionID); err != nil {
			slog.Warn("start queued answer failed", "session", sessionID, "error", err)
		}
	case released && services.WorktreeLaunches.Get(sessionID) == nil:
		// Nothing else would start it. A launch does so once its folder is there.
		if _, err := s.startStagedIfIdle(sessionID); err != nil {
			slog.Warn("start held prompt failed", "session", sessionID, "error", err)
		}
	}
	return queued, err
}

// stage queues dto at the back, or at the front when it must run next.
// Steer stages at the front.
func (s *Service) stage(sessionID string, dto Prompt, front bool) (*types.QueuedPrompt, error) {
	queued, _, err := s.stageAndRelease(sessionID, dto, front)
	return queued, err
}

// stageAndRelease also reports whether the prompt ended the hold of a Stop all.
func (s *Service) stageAndRelease(sessionID string, dto Prompt, front bool) (queued *types.QueuedPrompt, released bool, err error) {
	if err := s.moveLock(sessionID); err != nil {
		return nil, false, err
	}
	header, err := s.sessions.Header(sessionID)
	if err != nil {
		return nil, false, err
	}
	if header == nil {
		return nil, false, ErrNoSession
	}
	// A queued prompt is a send too: it unsettles (and Steer inherits this).
	s.unsettleOnSend(sessionID)
	utils.MarkHeldFilesSent(sessionID, dto.ContextFiles)
	qp := &types.QueuedPrompt{
		ID: utils.RandomID(), SessionID: sessionID, Prompt: dto.Text, ContextFiles: dto.ContextFiles,
		Annotations: dto.Annotations,
		ModelID:     dto.ModelID, Provider: dto.Provider, ApprovalMode: dto.ApprovalMode,
		Source: dto.Source, SourceProvider: dto.SourceProvider, CreatedAt: time.Now().UTC().Format(time.RFC3339),
		ClientMessageID: dto.ClientMessageID, SenderSessionID: dto.SenderSessionID,
	}
	for _, a := range dto.Attachments {
		qp.Attachments = append(qp.Attachments, types.QueuedAttachment{Data: a.Data, MimeType: a.MimeType})
	}
	released = s.held(sessionID) && s.endsHold(dto)
	// Before the row, or a run that takes the prompt at once would miss it and
	// leave it here for good.
	dto.queuedIn = sessionID
	s.mu.Lock()
	s.pending[qp.ID] = dto
	s.mu.Unlock()
	if front {
		err = s.sessions.SaveQueuedPromptFirst(sessionID, *qp)
	} else {
		err = s.sessions.SaveQueuedPrompt(sessionID, *qp)
	}
	if err == nil {
		// A move that began meanwhile may have missed it.
		if err = s.moveLock(sessionID); err != nil {
			_, _ = s.sessions.DeleteQueuedPrompt(sessionID, qp.ID)
		}
	}
	if err != nil {
		s.takePending(qp.ID)
		return nil, false, err
	}
	if released {
		s.release(sessionID)
	}
	s.broadcastQueue(sessionID, false)
	if header.Pilot && !front && dto.Source == "" && session.PilotEnabled() {
		s.answerWithMessage(sessionID, dto.Text)
	}
	return qp, released, nil
}

// broadcastQueue tells everyone watching the run what the queue holds now.
// drained marks that the front prompt just started running rather than the
// queue being edited or cleared.
func (s *Service) broadcastQueue(sessionID string, drained bool) {
	s.mu.Lock()
	hub := activeHubLocked(s.active, sessionID)
	s.mu.Unlock()
	if hub == nil {
		return
	}
	queue, err := s.sessions.ListQueuedPrompts(sessionID)
	if err != nil {
		slog.Warn("queue broadcast: list failed", "session", sessionID, "err", err)
		return
	}
	event := loop.Event{Kind: loop.EventQueueUpdated, QueuedAll: queue, Drained: drained}
	if !drained && len(queue) > 0 {
		event.Queued = &queue[0]
	}
	hub.Broadcast(event)
}

// startStagedIfIdle runs the next queued prompt now when no run is active and
// reports whether it did. If the run that would drain it started meanwhile,
// the prompt goes back in the queue. A session with a question to the user keeps
// its queue until they answer, and one that Stop all ended until they write.
func (s *Service) startStagedIfIdle(sessionID string) (bool, error) {
	if s.IsActive(sessionID) || s.needsAnswer(sessionID) || s.held(sessionID) {
		return false, nil
	}
	staged, ok := s.takeStaged(sessionID)
	if !ok {
		return false, nil
	}
	if _, err := s.StartRun(sessionID, staged); err != nil {
		if errors.Is(err, ErrActive) {
			_, err = s.QueuePrompt(sessionID, staged)
		}
		if err != nil {
			s.dropAsks(sessionID, session.ChildFailed, err.Error(), staged.ClientMessageID)
		}
		return false, err
	}
	return true, nil
}

// EditQueuedPrompt edits the prompt that runs next in place (keeps its id).
// Returns (nil, nil) when nothing is queued.
func (s *Service) EditQueuedPrompt(sessionID string, dto Prompt) (*types.QueuedPrompt, error) {
	s.joinMu.Lock()
	defer s.joinMu.Unlock()
	existing, err := s.sessions.GetQueuedPrompt(sessionID)
	if err != nil || existing == nil {
		return nil, err
	}
	existing.Prompt = dto.Text
	existing.ContextFiles = dto.ContextFiles
	utils.MarkHeldFilesSent(sessionID, dto.ContextFiles)
	existing.Annotations = dto.Annotations
	existing.ModelID = dto.ModelID
	existing.Provider = dto.Provider
	existing.ApprovalMode = dto.ApprovalMode
	existing.Source = dto.Source
	existing.SourceProvider = dto.SourceProvider
	existing.Attachments = nil
	for _, a := range dto.Attachments {
		existing.Attachments = append(existing.Attachments, types.QueuedAttachment{Data: a.Data, MimeType: a.MimeType})
	}
	if err := s.sessions.SaveQueuedPrompt(sessionID, *existing); err != nil {
		return nil, err
	}
	s.mu.Lock()
	dto.ClientMessageID, dto.queuedIn = existing.ClientMessageID, sessionID
	s.pending[existing.ID] = dto
	s.mu.Unlock()
	s.broadcastQueue(sessionID, false)
	return existing, nil
}

// QueuedPrompt returns the prompt that runs next, or nil when none is queued.
func (s *Service) QueuedPrompt(sessionID string) (*types.QueuedPrompt, error) {
	return s.sessions.GetQueuedPrompt(sessionID)
}

// QueuedPrompts returns the whole queue, next-to-run first.
func (s *Service) QueuedPrompts(sessionID string) ([]types.QueuedPrompt, error) {
	return s.sessions.ListQueuedPrompts(sessionID)
}

// RemoveQueuedPrompt discards one queued prompt and reports whether it was
// queued.
func (s *Service) RemoveQueuedPrompt(sessionID, queueID string) (bool, error) {
	queue, err := s.sessions.ListQueuedPrompts(sessionID)
	if err != nil {
		return false, err
	}
	for _, qp := range queue {
		if qp.ID == queueID {
			return s.removeQueued(sessionID, qp, session.ChildStopped, messageRemoved)
		}
	}
	return false, nil
}

const messageRemoved = "Your message was removed before it was read."

// removeQueued discards one queued prompt. A pilot that waits for the answer to
// it is told state and why.
func (s *Service) removeQueued(sessionID string, qp types.QueuedPrompt, state, why string) (bool, error) {
	deleted, err := s.sessions.DeleteQueuedPrompt(sessionID, qp.ID)
	if err != nil {
		return false, err
	}
	s.mu.Lock()
	delete(s.pending, qp.ID)
	s.mu.Unlock()
	if deleted {
		s.dropAsks(sessionID, state, why, qp.ClientMessageID)
		s.broadcastQueue(sessionID, false)
	}
	return deleted, nil
}

// ClearQueuedPrompt discards every queued prompt. Returns true when any was
// queued.
func (s *Service) ClearQueuedPrompt(sessionID string) (bool, error) {
	queue, err := s.sessions.ListQueuedPrompts(sessionID)
	if err != nil {
		return false, err
	}
	cleared, err := s.sessions.ClearQueuedPrompt(sessionID)
	if err != nil {
		return false, err
	}
	s.mu.Lock()
	for _, qp := range queue {
		delete(s.pending, qp.ID)
	}
	s.mu.Unlock()
	if len(queue) > 0 {
		s.broadcastQueue(sessionID, false)
	}
	s.dropAsks(sessionID, session.ChildStopped, messageRemoved, cleared...)
	return len(queue) > 0, nil
}

// Steer halts the active run and queues dto at the front, so it starts as the
// next turn as soon as the aborted run settles. When no run is active the
// prompt starts as a fresh run instead, so the caller never has to race the
// settle itself: steered is true either way.
func (s *Service) Steer(sessionID string, dto Prompt) (bool, error) {
	return s.steerPrompt(sessionID, dto)
}

// SteerQueued steers by queue id: the server pops that prompt itself, so the
// caller sends just an id — no delete-then-steer dance, no body to rebuild.
// A missing id returns ErrQueuedNotFound. When idle the prompt starts as a
// fresh run (send-now); while running it pivots the active turn.
func (s *Service) SteerQueued(sessionID, queueID string) (bool, error) {
	s.joinMu.Lock()
	defer s.joinMu.Unlock()
	queued, err := s.sessions.GetQueuedPrompt(sessionID)
	if err != nil {
		return false, err
	}
	if queued == nil || queued.ID != queueID {
		return false, ErrQueuedNotFound
	}
	s.release(sessionID)
	if !s.IsActive(sessionID) {
		// Send-now: pop the staged row, then start it as a fresh run. The
		// in-memory pending copy carries the fields the row does not keep
		// (thinking); fall back to rebuilding from the row after a restart.
		if _, err := s.sessions.DeleteQueuedPrompt(sessionID, queueID); err != nil {
			return false, err
		}
		dto, ok := s.takePending(queueID)
		if !ok {
			dto = storedToPrompt(queued)
		}
		if _, err := s.StartRun(sessionID, dto); err != nil {
			if errors.Is(err, ErrActive) {
				// A run started meanwhile; put the prompt back at the front
				// and pivot it instead.
				s.mu.Lock()
				s.pending[queueID] = dto
				s.mu.Unlock()
				if err := s.sessions.SaveQueuedPromptFirst(sessionID, *queued); err != nil {
					return false, err
				}
				return s.pivotStaged(sessionID)
			}
			s.dropAsks(sessionID, session.ChildFailed, err.Error(), dto.ClientMessageID)
			return false, err
		}
		return true, nil
	}
	// Running: the prompt is already staged, so just cancel the active turn
	// and let it drain next. Its row stays put until the drain pops it.
	return s.pivotStaged(sessionID)
}

// pivotStaged cancels the active run with the steer cause, leaving the
// front staged prompt to drain as the next turn. Returns true when a run
// was pivoted; when the run already settled, the staged prompt starts as
// its own run so it is never dropped.
func (s *Service) pivotStaged(sessionID string) (bool, error) {
	// Abort without clearing: the staged prompt must survive to drain.
	// cancelActive cancels under the service lock — reading ar.cancel after
	// unlocking would race execute()'s turn-boundary swap (turns.go) and
	// could cancel the wrong (not-yet-started) turn's context instead.
	if s.cancelActive(sessionID, errRunSteered) == nil {
		if _, err := s.startStagedIfIdle(sessionID); err != nil {
			return false, err
		}
		return true, nil
	}
	s.decisions.RejectAllForSession(sessionID, "Run steered")
	slog.Info("run steered", "session", sessionID)
	return true, nil
}

// steerPrompt stages dto at the front and pivots it into the active run, or
// starts it fresh when idle. The staging here always mints a new id.
func (s *Service) steerPrompt(sessionID string, dto Prompt) (bool, error) {
	if !s.IsActive(sessionID) {
		if _, err := s.StartRun(sessionID, dto); err != nil {
			if errors.Is(err, ErrActive) {
				// A run started meanwhile; fall through to the pivot below.
			} else {
				return false, err
			}
		} else {
			return true, nil
		}
	}
	s.joinMu.Lock()
	defer s.joinMu.Unlock()
	if _, err := s.stage(sessionID, dto, true); err != nil {
		return false, err
	}
	return s.pivotStaged(sessionID)
}

// takePending removes and returns the in-memory prompt staged under id, if
// any. Backs SteerQueued's send-now fast path.
func (s *Service) takePending(id string) (Prompt, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	dto, ok := s.pending[id]
	delete(s.pending, id)
	return dto, ok
}

// storedToPrompt rebuilds a Prompt from its stored queue row (the restart
// path, where the in-memory pending copy is gone).
func storedToPrompt(qp *types.QueuedPrompt) Prompt {
	out := Prompt{
		Text: qp.Prompt, ContextFiles: qp.ContextFiles, Annotations: qp.Annotations,
		ModelID: qp.ModelID, Provider: qp.Provider,
		ApprovalMode: qp.ApprovalMode, Source: qp.Source, SourceProvider: qp.SourceProvider,
		ClientMessageID: qp.ClientMessageID, SenderSessionID: qp.SenderSessionID, queuedIn: qp.SessionID,
	}
	for _, a := range qp.Attachments {
		out.Attachments = append(out.Attachments, Attachment{Data: a.Data, MimeType: a.MimeType})
	}
	return out
}

func (s *Service) takeStaged(sessionID string) (Prompt, bool) {
	dto, _, ok := s.takeStagedRow(sessionID)
	return dto, ok
}

// takeStagedRow is takeStaged plus the stored row, for callers that must
// broadcast what drained. The in-memory copy restores thinking; the row is
// the source of truth for everything else.
func (s *Service) takeStagedRow(sessionID string) (Prompt, *types.QueuedPrompt, bool) {
	stored, err := s.sessions.PopQueuedPrompt(sessionID)
	if err != nil || stored == nil {
		return Prompt{}, nil, false
	}
	s.mu.Lock()
	dto, ok := s.pending[stored.ID]
	delete(s.pending, stored.ID)
	s.mu.Unlock()
	if ok {
		return dto, stored, true
	}
	return storedToPrompt(stored), stored, true
}

func activeHubLocked(active map[string]*activeRun, sessionID string) *Hub {
	if ar, ok := active[sessionID]; ok {
		return ar.hub
	}
	return nil
}
