// Messages between pilots. The reply that ends the turn which read one goes
// back to the pilot that wrote it, as a report.
package run

import (
	"context"
	"errors"
	"log/slog"
	"slices"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
)

// askRead notes that a turn has taken in a message from another pilot.
func (s *Service) askRead(dto Prompt) {
	if !session.IsAsk(dto.ClientMessageID) {
		return
	}
	if err := s.sessions.AskRead(dto.ClientMessageID); err != nil {
		slog.Warn("record read message failed", "message", dto.ClientMessageID, "error", err)
	}
}

func (s *Service) openAsks(sessionID, state string) []session.ChildRun {
	asks, err := s.sessions.OpenAsks(sessionID, state)
	if err != nil {
		slog.Warn("read messages between pilots failed", "session", sessionID, "error", err)
	}
	return asks
}

// endAsks answers the messages that a turn has read, now that it is over. last
// says that no turn follows in this run.
func (s *Service) endAsks(ctx context.Context, sessionID string, hub *Hub, turnErr error, last bool) {
	// A run that was given up on may come back while a newer one is answering.
	if s.Hub(sessionID) != hub {
		return
	}
	// A turn that was steered goes on in the next one, and one that a shutdown cut
	// off is settled at the next start.
	if s.closing.Load() || !last && errors.Is(context.Cause(ctx), errRunSteered) {
		return
	}
	asks := s.openAsks(sessionID, session.ChildRunning)
	if len(asks) == 0 {
		return
	}
	state, summary := session.ChildFinished, ""
	switch {
	case ctx.Err() != nil:
		state = session.ChildStopped
	case turnErr != nil:
		state, summary = session.ChildFailed, turnErr.Error()
	default:
		if summary = s.lastTurnReply(sessionID); summary == "" {
			summary = "It ended without a reply."
		}
	}
	s.answerAsks(asks, state, cutReport(summary, background.SummaryLimit))
}

// lastTurnReply is what the session said last since it read a message, or "".
// Anything before that was meant for someone else.
func (s *Service) lastTurnReply(sessionID string) string {
	splits, err := s.sessions.LoadSplit(sessionID, session.SplitQuery{RecentPrompts: 1})
	if err != nil {
		slog.Warn("read reply failed", "session", sessionID, "error", err)
		return ""
	}
	history, _ := decodeSplits(splits)
	for _, message := range slices.Backward(history) {
		switch m := message.(type) {
		case loop.UserMessage:
			return ""
		case loop.AssistantMessage:
			if text := assistantText(m); text != "" {
				return text
			}
		}
	}
	return ""
}

// dropAsks answers messages that left the queue and will never be read.
func (s *Service) dropAsks(sessionID, state, why string, removed ...string) {
	if !slices.ContainsFunc(removed, session.IsAsk) {
		return
	}
	asks := slices.DeleteFunc(s.openAsks(sessionID, session.ChildQueued), func(ask session.ChildRun) bool {
		return !slices.Contains(removed, ask.RunID)
	})
	s.answerAsks(asks, state, why)
}

// refuseAsks takes messages out of the queue that no run will come to read, and
// says so to the pilots that wrote them.
func (s *Service) refuseAsks(sessionID, state, why string) {
	if len(s.openAsks(sessionID, session.ChildQueued)) == 0 {
		return
	}
	queue, err := s.sessions.ListQueuedPrompts(sessionID)
	if err != nil {
		slog.Warn("read queue failed", "session", sessionID, "error", err)
		return
	}
	for _, qp := range queue {
		if !session.IsAsk(qp.ClientMessageID) {
			continue
		}
		if _, err := s.removeQueued(sessionID, qp, state, why); err != nil {
			slog.Warn("remove queued message failed", "session", sessionID, "error", err)
		}
	}
}

// WakeOwed wakes every session that has a report to read.
func (s *Service) WakeOwed() {
	owed, err := s.sessions.ParentsOwed()
	if err != nil {
		slog.Warn("read owed reports failed", "error", err)
	}
	for _, id := range owed {
		s.wakeIfIdle(id)
	}
}

// answerDeleted answers what a deleted session was still asked.
func (s *Service) answerDeleted(sessionID string) {
	s.answerAsks(append(s.openAsks(sessionID, session.ChildQueued), s.openAsks(sessionID, session.ChildRunning)...), session.ChildStopped, "It was deleted.")
}

func (s *Service) answerAsks(asks []session.ChildRun, state, summary string) {
	for _, ask := range asks {
		if err := s.sessions.EndAsk(ask.RunID, state, summary); err != nil {
			slog.Warn("answer message failed", "session", ask.ChildID, "error", err)
		}
	}
	for _, ask := range asks {
		s.wakeIfIdle(ask.ParentID)
	}
}
