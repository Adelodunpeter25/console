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
)

// execute drives one turn per loop iteration, draining a staged prompt as
// the next turn when the previous settled cleanly. A failed turn holds
// (not auto-runs, not drops) any staged prompt. One hub spans the whole
// chain so subscribers keep gap-free sequence numbers.
func (s *Service) execute(ctx context.Context, sessionID, runID string, first Prompt, firstProvider loop.Provider, firstProviderID string, hub *Hub, done chan struct{}) {
	defer close(done)
	defer func() {
		// Browser tabs opened by this run's browser kernel are run-scoped:
		// close them here instead of relying on the model to remember. The
		// handler bound to this run is the one that can reach its tabs.
		if s.browseruseManager != nil && s.browserManager != nil {
			ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
			s.browseruseManager.CloseOwnedTabs(ctx, sessionID, s.browserManager.HandlerFor(sessionID))
			cancel()
		}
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
	// Per-run account pins: the provider's active account is resolved once
	// per run and stays pinned even if the user switches (decision 7).
	pins := &accountPins{}
	// Mark working once per run, not per turn: a drained staged prompt keeps
	// the same run (and therefore the same status) across its turns.
	s.setStatus(sessionID, "working")
	runStartedAt := time.Now()
	hub.Broadcast(loop.Event{Kind: loop.EventSessionStart, StartedAt: runStartedAt})
	var runErr error
	for {
		turnErr := s.runOneTurn(currentCtx, sessionID, runID, current, hub, &currentProvider, &currentProviderID, pins)
		runErr = turnErr
		if turnErr != nil && !errors.Is(turnErr, context.Canceled) {
			slog.Warn("run turn error", "session", sessionID, "error", turnErr)
			s.persistRunError(sessionID, turnErr)
		}
		next, hasNext := s.nextTurn(currentCtx, turnErr, sessionID, hub)
		if !hasNext {
			// Terminal frame: sessionEnd always closes the wire stream, on
			// done and on abort alike.
			aborted := currentCtx.Err() != nil
			if aborted {
				// Abort/steer is a user action, not a failure: settle done
				// never needs_attention.
				s.setStatus(sessionID, "done")
			} else if runErr == nil {
				s.finishRun(sessionID, "done")
			} else {
				s.finishRun(sessionID, "needs_attention")
			}
			// Release the session before the hub closes: a run that has
			// observably finished must leave the session free, or a client
			// that starts the next run the moment this one ends is told the
			// session is busy. The status is written first, and this run's
			// pending decisions are cleared before a new run can install its
			// own, so neither can be clobbered by the other.
			// Release the session before the hub closes: a run that has
			// observably finished must leave the session free, or a client
			// that starts the next run the moment this one ends is told the
			// session is busy. The status is written first, and this run's
			// pending decisions are cleared before a new run can install its
			// own, so neither can be clobbered by the other.
			if s.releaseSlot(sessionID, hub) {
				s.decisions.RejectAllForSession(sessionID, "Run ended")
			}
			hub.Broadcast(loop.Event{Kind: loop.EventSessionEnd})
			if aborted {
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
				}
			}
			return
		}
		nextCtx, nextCancel := context.WithCancelCause(context.Background())
		s.mu.Lock()
		if ar, ok := s.active[sessionID]; ok && ar.hub == hub {
			ar.cancel = nextCancel
		} else {
			nextCancel(errRunAborted)
		}
		s.mu.Unlock()
		current, currentCtx = next, nextCtx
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
	staged, ok := s.takeStaged(sessionID)
	if !ok {
		// Work that finished while this run was settling would otherwise be
		// stranded: the listener saw an active run and skipped the wake.
		if turnErr == nil && ctx.Err() == nil {
			if work := s.BackgroundWorkManager(); work != nil && work.HasUndelivered(sessionID) {
				return Prompt{Synthetic: true}, true
			}
		}
		return Prompt{}, false
	}
	s.broadcastQueue(sessionID, true)
	return staged, true
}
