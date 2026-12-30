// Messages that join a pilot's running turn: before each provider request the
// queue is emptied into the conversation, so the next step takes them into
// account. Other chats run each queued prompt as a turn of its own.
package run

import (
	"context"
	"errors"
	"log/slog"
	"slices"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// joinRules is what a turn was started with. A message that asks for something
// else waits for a turn of its own. Only the turn's own goroutine uses it.
type joinRules struct {
	provider, model string
	// thinking lists the levels that mean the one the turn runs at.
	thinking []string
	mode     func() permissions.Mode
	images   bool
	// requested is set after the turn's first provider request.
	requested bool
	// unanswered is set when the user wrote while the agent was working.
	unanswered bool
}

func (r *joinRules) takeUnanswered() bool {
	unanswered := r.unanswered
	r.unanswered = false
	return unanswered
}

func (r *joinRules) allow(header *types.SessionHeader, dto Prompt) bool {
	provider, model := dto.Provider, dto.ModelID
	if provider == "" {
		provider = header.Provider
	}
	if model == "" {
		model = header.ModelID
	}
	mode := permissions.Normalize(dto.ApprovalMode)
	if saved := permissions.Normalize(header.ApprovalMode); dto.ApprovalMode == "" || saved == permissions.FullAccess {
		mode = saved
	}
	if provider != r.provider || model != r.model || !slices.Contains(r.thinking, dto.Thinking) || mode != r.mode() {
		return false
	}
	if len(dto.Attachments) > 0 && !r.images {
		return false
	}
	// These are worked out when a turn starts.
	if len(session.ParseDollarRefs(dto.Text)) > 0 || parseModelRef(dto.Text) != "" {
		return false
	}
	for _, c := range Capabilities {
		if c.Split == nil {
			continue
		}
		if _, ok := c.Split(dto.Text); ok {
			return false
		}
	}
	return true
}

// joinQueued moves queued prompts, oldest first, into the running turn, up to
// the first one that has to wait. Each is saved as an ordinary user message.
func (s *Service) joinQueued(ctx context.Context, sessionID string, rules *joinRules, turns *turnTracker, push func(loop.Event)) []loop.UserMessage {
	working := rules.requested
	rules.requested = true
	if !session.PilotEnabled() {
		return nil
	}
	s.joinMu.Lock()
	defer s.joinMu.Unlock()
	// A run being stopped or steered leaves the queue alone.
	if ctx.Err() != nil || s.held(sessionID) {
		return nil
	}
	queue, err := s.sessions.ListQueuedPrompts(sessionID)
	if err != nil {
		slog.Warn("join queued prompts: list failed", "session", sessionID, "error", err)
		return nil
	}
	if len(queue) == 0 {
		return nil
	}
	header, err := s.sessions.Header(sessionID)
	if err != nil || header == nil {
		return nil
	}
	var joined []loop.UserMessage
	var started []loop.Event
	for i := range queue {
		s.mu.Lock()
		dto, ok := s.pending[queue[i].ID]
		s.mu.Unlock()
		if !ok {
			dto = storedToPrompt(&queue[i])
		}
		if !rules.allow(header, dto) {
			break
		}
		attachments, err := normalizePromptAttachments(dto.Attachments)
		if err != nil {
			// Its own turn reports the bad image.
			break
		}
		user := loop.UserMessage{
			Role: loop.RoleUser, Content: dto.Text, ContextFiles: dto.ContextFiles, Annotations: dto.Annotations,
			Source: dto.Source, SourceProvider: dto.SourceProvider, ApprovalMode: string(rules.mode()),
			SourceSessionID: dto.SenderSessionID, SourceServerID: s.senderServer(sessionID, dto),
		}
		for _, a := range attachments {
			user.Attachments = append(user.Attachments, loop.ImageAttachment{Data: a.Data, MimeType: a.MimeType})
		}
		record := userMessageRecord(user)
		if dto.ClientMessageID != "" {
			record.ID = clientUserMessageID(dto.ClientMessageID)
		}
		added, err := s.sessions.JoinQueuedPrompt(sessionID, queue[i].ID, record)
		if err != nil {
			slog.Warn("join queued prompt failed", "session", sessionID, "error", err)
			break
		}
		s.takePending(queue[i].ID)
		if !added {
			continue
		}
		turns.advance(record.ID)
		s.resetWakes(header, dto)
		s.askRead(dto)
		if working && dto.Source == "" {
			rules.unanswered = true
		}
		wireUser := s.withImageRefs(sessionID, user)
		joined = append(joined, user)
		started = append(started, loop.Event{Kind: loop.EventTurnStart, Text: dto.Text, Source: dto.Source, SourceProvider: dto.SourceProvider, User: &wireUser, UserMessageID: record.ID})
	}
	if len(joined) == 0 {
		return nil
	}
	// The next edit of a file is compared with how the new message found it.
	s.snapshots.drop(sessionID)
	left, err := s.sessions.ListQueuedPrompts(sessionID)
	if err != nil {
		slog.Warn("join queued prompts: list failed", "session", sessionID, "error", err)
	} else {
		push(loop.Event{Kind: loop.EventQueueUpdated, QueuedAll: left, Drained: true})
	}
	for _, event := range started {
		push(event)
	}
	return joined
}

// answerWithMessage passes a message the user sent on as the reply to any
// question the agent is waiting on. The message would otherwise wait behind it.
func (s *Service) answerWithMessage(sessionID, text string) {
	for _, question := range s.PendingQuestions(sessionID) {
		s.AnswerQuestion(sessionID, question.RequestID, tools.AskAnswer{Text: text})
	}
}

// askUnlessMessaged refuses a question while a message from the user is waiting
// to be read. It is not taken as the answer, as the user has not seen the
// question.
func (s *Service) askUnlessMessaged(sessionID string, ask tools.AskHandler) tools.AskHandler {
	return func(ctx context.Context, req tools.AskQuestionRequest) (tools.AskAnswer, error) {
		if session.PilotEnabled() {
			queue, err := s.sessions.ListQueuedPrompts(sessionID)
			if err == nil && slices.ContainsFunc(queue, func(qp types.QueuedPrompt) bool { return qp.Source == "" }) {
				return tools.AskAnswer{}, errors.New("the question was not shown, because the user has just sent this chat a message that is not read yet; it arrives after this step. Ask again afterwards if you still need to")
			}
		}
		return ask(ctx, req)
	}
}
