// Per-turn drive: chain turns with staged-prompt drain (execute/nextTurn),
// build one agent per prompt (runOneTurn), and swap DefaultTools entries
// for per-run bound instances (replaceTool).
package run

import (
	"context"
	"errors"
	"log/slog"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
)

// execute drives one turn per loop iteration, draining a staged prompt as
// the next turn when the previous settled cleanly. A failed turn holds
// (not auto-runs, not drops) any staged prompt. One hub spans the whole
// chain so subscribers keep gap-free sequence numbers.
func (s *Service) execute(ctx context.Context, sessionID, runID string, first Prompt, firstProvider loop.Provider, firstProviderID string, hub *Hub, done chan struct{}, pins *accountPins) {
	defer s.clearTemporary()
	defer close(done)
	defer func() {
		// Pre-write snapshots are only meaningful for the run that captured
		// them; release them with the run so the map cannot grow unbounded
		// across a long-lived server.
		s.snapshots.drop(sessionID)
		// Backstop for the paths that never reach the terminal branch: the
		// slot is normally released before the hub closes, so that a run
		// which has observably finished frees the session for the next one.
		if s.releaseSlot(sessionID, hub) {
			s.decisions.RejectAllForSession(sessionID, "Run ended")
		}
	}()

	current, currentCtx := first, ctx
	currentProvider, currentProviderID := firstProvider, firstProviderID
	// Mark working once per run, not per turn: a drained staged prompt keeps
	// the same run (and therefore the same status) across its turns.
	s.setStatus(sessionID, "working")
	runStartedAt := time.Now()
	hub.Broadcast(loop.Event{Kind: loop.EventSessionStart, StartedAt: runStartedAt})
	var runErr error
	for {
		turnErr := s.runOneTurn(currentCtx, sessionID, runID, current, hub, &currentProvider, &currentProviderID, pins)
		runErr = turnErr
		s.endAsks(currentCtx, sessionID, hub, turnErr, false)
		if turnErr != nil && !errors.Is(turnErr, context.Canceled) {
			slog.Warn("run turn error", "session", sessionID, "error", turnErr)
			s.persistRunError(sessionID, turnErr)
		}
		next, hasNext := s.nextTurn(currentCtx, turnErr, sessionID, hub)
		if hasNext {
			nextCtx, nextCancel := context.WithCancelCause(context.Background())
			s.mu.Lock()
			if ar, ok := s.active[sessionID]; ok && ar.hub == hub {
				ar.cancel = nextCancel
			} else {
				nextCancel(errRunAborted)
			}
			s.mu.Unlock()
			currentCtx = nextCtx
			// A Stop all since nextTurn looked has cancelled the turn before this one.
			if s.held(sessionID) {
				nextCancel(errRunAborted)
				hasNext = false
				if !next.Synthetic {
					if _, err := s.stage(sessionID, next, true); err != nil {
						slog.Warn("hold queued prompt failed", "session", sessionID, "error", err)
						s.dropAsks(sessionID, session.ChildFailed, err.Error(), next.ClientMessageID)
					}
				}
			}
		}
		if !hasNext {
			s.endAsks(currentCtx, sessionID, hub, runErr, true)
			// Terminal frame: sessionEnd always closes the wire stream, on
			// done and on abort alike.
			aborted := currentCtx.Err() != nil
			waiting := errors.Is(context.Cause(currentCtx), errRunWaiting)
			if waiting {
				s.finishRun(sessionID, "needs_attention")
			} else if aborted {
				// Abort/steer is a user action, not a failure: settle done
				// never needs_attention.
				s.setStatus(sessionID, "done")
			} else if runErr == nil {
				s.finishRun(sessionID, "done")
			} else {
				s.finishRun(sessionID, "needs_attention")
			}
			parent := s.endChildRun(currentCtx, sessionID, runID, runErr)
			// Release the session before the hub closes: a run that has
			// observably finished must leave the session free, or a client
			// that starts the next run the moment this one ends is told the
			// session is busy. The status is written first, and this run's
			// pending decisions are cleared before a new run can install its
			// own, so neither can be clobbered by the other.
			if aborted && !waiting {
				s.lastStopped.Store(sessionID, true)
			}
			if s.releaseSlot(sessionID, hub) {
				s.decisions.RejectAllForSession(sessionID, "Run ended")
				s.sessions.PublishToStarters(sessionID)
			}
			hub.Broadcast(loop.Event{Kind: loop.EventSessionEnd})
			if waiting {
				hub.Close(OutcomeDone)
				// A message the user sent meanwhile is their answer.
				if _, err := s.answerFromQueue(sessionID); err != nil {
					slog.Warn("start queued answer failed", "session", sessionID, "error", err)
				}
			} else if aborted {
				hub.Close(OutcomeAborted)
				// Stop ends this run, not the queue: each staged prompt starts
				// as its own run, oldest first. Draining them here as turns of
				// this run would hold the active slot and reject the next send.
				if _, err := s.startStagedIfIdle(sessionID); err != nil {
					slog.Warn("start prompt queued during settle", "session", sessionID, "error", err)
				}
			} else {
				hub.Close(OutcomeDone)
				if runErr == nil {
					s.notifyDone(sessionID)
					// A prompt queued after nextTurn looked but before the slot was
					// released would never be drained: nothing is running to drain it.
					started, err := s.startStagedIfIdle(sessionID)
					if err != nil {
						slog.Warn("start prompt queued during settle", "session", sessionID, "error", err)
					}
					if !started {
						s.startSuggestions(sessionID, currentProviderID, suggestionModelID(s, sessionID, current), pins)
					}
				} else {
					// The queue waits for the user now, but another pilot can send again.
					s.refuseAsks(sessionID, session.ChildFailed, "Your message was not read. The turn before it failed: "+runErr.Error())
				}
			}
			// A completion landing between nextTurn's check and the slot
			// release saw an active run and could not wake the session.
			// After a Stop, a report that was already there stays for the next turn;
			// it must not start the agent again at once.
			stays := func(item background.Work) bool { return session.PilotEnabled() && awayReport(item) }
			if work := s.BackgroundWorkManager(); waiting || !aborted ||
				work != nil && work.HasUndeliveredWhere(sessionID, func(item background.Work) bool { return !stays(item) }) {
				s.wakeIfIdle(sessionID)
			}
			if parent != "" {
				s.wakeIfIdle(parent)
			}
			return
		}
		current = next
		// Answers are kept for a run that ends to wait. This one went on.
		s.answersRead(sessionID)
		if next.startedBy() != session.StartedByUser {
			if err := s.sessions.ReportChildRun(runID); err != nil {
				slog.Warn("record child run failed", "session", sessionID, "error", err)
			}
		}
	}
}

// nextTurn decides whether a staged prompt drains as the next turn. A clean
// settle always drains; a steer cancel drains the staged prompt (halt now,
// it runs next on the same run). An abort-cancel settle must NOT drain:
// the queue survives Stop and each prompt starts as its own run via
// startStagedIfIdle, so draining here would keep this run's slot held and
// reject the user's next send with ErrActive.
func (s *Service) nextTurn(ctx context.Context, turnErr error, sessionID string, hub *Hub) (Prompt, bool) {
	if turnErr != nil && !errors.Is(turnErr, context.Canceled) {
		return Prompt{}, false
	}
	if ctx.Err() != nil && context.Cause(ctx) != errRunSteered {
		return Prompt{}, false
	}
	// Stop all is about to end this run.
	if s.held(sessionID) {
		return Prompt{}, false
	}
	staged, ok := s.takeStaged(sessionID)
	if !ok {
		// Work that finished while this run was settling would otherwise be
		// stranded: the listener saw an active run and skipped the wake.
		if turnErr == nil && ctx.Err() == nil {
			if s.hasNews(sessionID) {
				return Prompt{Synthetic: true}, true
			}
		}
		return Prompt{}, false
	}
	s.broadcastQueue(sessionID, true)
	return staged, true
}
