// Temporary sessions: they work for the session that started them, stop with it,
// and are deleted once it has read their report.
package run

import (
	"context"
	"errors"
	"log/slog"
	"slices"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

var (
	// errRunCapped ends a temporary session that has gone on for too long. What
	// it found so far is its report.
	errRunCapped = errors.New("run reached its limit of tool results")
	// errStarterStopped ends a temporary session along with the one that started
	// it, which is then not woken to hear of it.
	errStarterStopped = errors.New("the session that started this one was stopped")
)

// temporaryLeftRunning is how long a command that a temporary session left in
// the background, which may be a dev server that never ends, keeps it.
const temporaryLeftRunning = 24 * time.Hour

// askNobody refuses a question of a temporary session, which the user never sees.
func askNobody(context.Context, tools.AskQuestionRequest) (tools.AskAnswer, error) {
	return tools.AskAnswer{}, errors.New("a temporary session cannot ask the user or get more access: do what you can without it, and put the question in your report")
}

// filesChat is the chat whose copy of the project the session's calls on other
// servers use. A temporary session shares that of its starter, as it shares its
// folder here.
func filesChat(header *types.SessionHeader) string {
	if header.Temporary && header.ParentSessionID != nil {
		return *header.ParentSessionID
	}
	return header.ID
}

// stopTemporary ends the temporary sessions that sessionID started. Their reports
// wait for its next turn.
func (s *Service) stopTemporary(sessionID string) {
	if s.sessions == nil || s.closing.Load() {
		return
	}
	ids, err := s.sessions.TemporaryChildren(sessionID)
	if err != nil {
		slog.Warn("read temporary sessions failed", "session", sessionID, "error", err)
	}
	for _, id := range ids {
		if err := s.sessions.ReportQuietly(id); err != nil {
			slog.Warn("quiet report failed", "session", id, "error", err)
		}
		_, _ = s.ClearQueuedPrompt(id)
		s.endForGood(id, errStarterStopped)
	}
}

// endForGood ends a temporary session. Nothing it left in the background wakes it
// again.
func (s *Service) endForGood(sessionID string, cause error) {
	s.endedTemporary.Store(sessionID, struct{}{})
	s.abortRun(sessionID, cause)
	s.stopDetached(sessionID)
}

func (s *Service) endedForGood(sessionID string) bool {
	_, ended := s.endedTemporary.Load(sessionID)
	return ended
}

// resultsLeft is how many tool results a temporary session may still get.
func resultsLeft(history []any) int {
	left := loop.SubagentMaxTurns
	for _, message := range history {
		left -= len(toolResultsOf(message))
	}
	return max(left, 1)
}

// ClearTemporary deletes the temporary sessions that are no longer needed. One
// that is still at work is deleted when it ends.
func (s *Service) ClearTemporary() { s.clearTemporary() }

func (s *Service) clearTemporary() {
	if s.sessions == nil || s.closing.Load() {
		return
	}
	spent, err := s.sessions.SpentSessions()
	if err != nil {
		slog.Warn("read temporary sessions failed", "error", err)
	}
	for _, old := range spent {
		if s.IsActive(old.ID) || s.stillEnding(old.ID) {
			continue
		}
		// What it left running wakes it when it ends, and it reports once more.
		if utils.NowMillis()-old.UpdatedAt < temporaryLeftRunning.Milliseconds() && s.leftRunning(old.ID) {
			continue
		}
		if _, err := s.sessions.SoftDelete(old.ID); err != nil {
			slog.Warn("delete temporary session failed", "session", old.ID, "error", err)
			continue
		}
		// A run that began meanwhile is ended here, and its own end deletes the rest.
		if s.Abort(old.ID) {
			continue
		}
		if deleted, err := s.sessions.PermanentDelete(old.ID); err != nil {
			slog.Warn("delete temporary session failed", "session", old.ID, "error", err)
		} else if deleted {
			s.NotifySessionDeleted(old.ID)
			s.ForgetRemote(old.ID)
			s.temporaryRuns.Delete(old.ID)
			s.endedTemporary.Delete(old.ID)
		}
	}
}

// stillEnding reports whether the last run has freed the session but still has
// to finish up. That run looks for what to delete once more at its very end.
func (s *Service) stillEnding(sessionID string) bool {
	done, ok := s.temporaryRuns.Load(sessionID)
	if !ok {
		return false
	}
	select {
	case <-done.(chan struct{}):
		return false
	default:
		return true
	}
}

func (s *Service) leftRunning(sessionID string) bool {
	work := s.BackgroundWorkManager()
	if work == nil {
		return false
	}
	return slices.ContainsFunc(work.List(sessionID), func(item background.Work) bool { return item.Status == background.StatusRunning }) ||
		work.HasUndelivered(sessionID) && !s.endedForGood(sessionID)
}
