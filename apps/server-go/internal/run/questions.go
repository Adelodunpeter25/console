// Questions that wait. A child's question is saved when it is asked. When the
// user does not answer in time the run ends, and their answer starts the next
// one.
package run

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"strings"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
)

// errRunWaiting ends a run whose question the user has not answered yet.
var errRunWaiting = errors.New("run waiting for an answer")

// askAndKeep saves each question the child asks, so it outlives the run.
func (s *Service) askAndKeep(sessionID, kind string, hub *Hub, ask tools.AskHandler) tools.AskHandler {
	return func(ctx context.Context, req tools.AskQuestionRequest) (tools.AskAnswer, error) {
		raw, err := json.Marshal(req)
		if err == nil {
			err = s.sessions.SaveQuestion(sessionID, session.SavedQuestion{ID: req.RequestID, Kind: kind, Request: string(raw)})
		}
		if err != nil {
			slog.Warn("save question failed", "session", sessionID, "error", err)
			return ask(ctx, req)
		}
		answer, err := ask(ctx, req)
		switch {
		case err == nil:
			// Kept until the run ends: a script that asks twice loses the first
			// answer when the second one makes it wait.
			s.saveAnswer(sessionID, req.RequestID, answer)
		case errors.Is(err, errQuestionTimeout) && s.endToWait(sessionID, hub):
			err = errors.New("the user has not answered yet, so this run ends here; their answer starts the next one")
		case hub.endsToWait.Load(), s.closing.Load():
		default:
			if err := s.sessions.DeleteQuestion(sessionID, req.RequestID); err != nil {
				slog.Warn("delete question failed", "session", sessionID, "error", err)
			}
		}
		return answer, err
	}
}

// endToWait ends the run that asked, and reports whether it was still going.
func (s *Service) endToWait(sessionID string, hub *Hub) bool {
	s.mu.Lock()
	ar, ok := s.active[sessionID]
	if !ok || ar.hub != hub {
		s.mu.Unlock()
		return false
	}
	hub.endsToWait.Store(true)
	ar.cancel(errRunWaiting)
	s.mu.Unlock()
	s.armAbortSettle(sessionID, ar)
	return true
}

func (s *Service) saveAnswer(sessionID, requestID string, answer tools.AskAnswer) bool {
	raw, err := json.Marshal(answer)
	saved := false
	if err == nil {
		saved, err = s.sessions.SaveAnswer(sessionID, requestID, string(raw))
	}
	if err != nil {
		slog.Warn("save answer failed", "session", sessionID, "error", err)
	}
	return saved
}

// answerSaved answers a question whose run has ended, and goes on once none is
// left open.
func (s *Service) answerSaved(sessionID, requestID string, answer tools.AskAnswer) bool {
	saved := s.savedQuestions(sessionID)
	for _, q := range saved {
		if q.ID != requestID || q.Answer != "" {
			continue
		}
		if q.Kind == session.QuestionFullAccess && answer.Text == tools.FullAccessApprove {
			if err := s.sessions.UpdateApprovalMode(sessionID, string(permissions.FullAccess)); err != nil {
				slog.Warn("switch to full access failed", "session", sessionID, "error", err)
				return false
			}
		}
		if !s.saveAnswer(sessionID, requestID, answer) {
			return false
		}
		s.release(sessionID)
		s.wakeIfIdle(sessionID)
		return true
	}
	return false
}

func (s *Service) savedQuestions(sessionID string) []session.SavedQuestion {
	saved, err := s.sessions.Questions(sessionID)
	if err != nil {
		slog.Warn("read questions failed", "session", sessionID, "error", err)
	}
	return saved
}

func openQuestions(saved []session.SavedQuestion) int {
	open := 0
	for _, q := range saved {
		if q.Answer == "" {
			open++
		}
	}
	return open
}

// waiting reports whether the session's run ended to wait for the user.
func (s *Service) waiting(sessionID string) bool {
	run, err := s.sessions.WaitingChildRun(sessionID)
	if err != nil {
		slog.Warn("read child run failed", "session", sessionID, "error", err)
	}
	return run != nil
}

// needsAnswer reports whether only the user can get the session going again.
func (s *Service) needsAnswer(sessionID string) bool {
	return s.waiting(sessionID) && openQuestions(s.savedQuestions(sessionID)) > 0
}

// answerFromQueue starts the user's oldest queued message in a waiting session.
// Any message from them counts as their answer; the rest of the queue waits.
func (s *Service) answerFromQueue(sessionID string) (bool, error) {
	if s.held(sessionID) {
		return false, nil
	}
	queue, err := s.sessions.ListQueuedPrompts(sessionID)
	if err != nil {
		return false, err
	}
	for i := range queue {
		if queue[i].Source != "" {
			continue
		}
		if taken, err := s.sessions.DeleteQueuedPrompt(sessionID, queue[i].ID); err != nil || !taken {
			return false, err
		}
		dto, ok := s.takePending(queue[i].ID)
		if !ok {
			dto = storedToPrompt(&queue[i])
		}
		_, err := s.StartRun(sessionID, dto)
		if errors.Is(err, ErrActive) {
			_, err = s.stage(sessionID, dto, true)
			return false, err
		}
		return err == nil, err
	}
	return false, nil
}

// answersContext tells the agent what became of the questions its last run
// asked. replied says that the user's message in this turn is the answer to
// those still open.
func (s *Service) answersContext(sessionID string, replied bool) string {
	var lines []string
	for _, q := range s.savedQuestions(sessionID) {
		var req tools.AskQuestionRequest
		_ = json.Unmarshal([]byte(q.Request), &req)
		var answer tools.AskAnswer
		_ = json.Unmarshal([]byte(q.Answer), &answer)
		text := answer.Text
		if len(answer.Multi) > 0 {
			text = strings.Join(answer.Multi, ", ")
		}
		line := fmt.Sprintf("You asked: %q", req.Question)
		switch {
		case q.Answer == "" && !replied:
			continue
		case q.Answer == "":
			line += "\nThe user replied with the message below."
		case q.Kind == session.QuestionFullAccess && text == tools.FullAccessApprove:
			line += "\nThe user approved. You are in Full Access mode now."
		case text == "":
			line += "\nThe user skipped this question."
		default:
			line += fmt.Sprintf("\nThe user answered: %q", text)
		}
		lines = append(lines, line)
	}
	if len(lines) == 0 {
		return ""
	}
	return "Your last run ended while it waited for the user, which is why its last code call shows as cancelled. Nothing that script had left to do was done.\n\n" + strings.Join(lines, "\n\n")
}

func (s *Service) answersRead(sessionID string) {
	if err := s.sessions.ClearQuestions(sessionID); err != nil {
		slog.Warn("clear questions failed", "session", sessionID, "error", err)
	}
}
