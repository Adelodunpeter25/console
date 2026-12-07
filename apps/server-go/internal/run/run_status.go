package run

import (
	"context"
	"errors"
	"log/slog"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// setStatus persists the indexed session status that session lists and the
// mobile home badge read back. Best-effort: a status write must never fail a
// run, and a stale value is repaired by the settle-on-read path in
// routes/sessions.go when the run is no longer active.
func (s *Service) setStatus(sessionID, status string) {
	if s.sessions == nil {
		return
	}
	if err := s.sessions.UpdateStatus(sessionID, status); err != nil {
		slog.Warn("run: session status update failed", "session", sessionID, "status", status, "error", err)
	}
}

// finishRun settles the status and marks the chat unread in one write.
// Best-effort like setStatus: it must never fail a run.
func (s *Service) finishRun(sessionID, status string) {
	if s.sessions == nil {
		return
	}
	if err := s.sessions.FinishRun(sessionID, status); err != nil {
		slog.Warn("run: finish run failed", "session", sessionID, "status", status, "error", err)
	}
}

// persistRunError writes a terminal failure as an assistant message so it
// survives reloads and appears on every client. Aborts are user actions rather
// than failures; context.Canceled also covers a steer into a staged prompt.
func (s *Service) persistRunError(sessionID string, err error) {
	if s.sessions == nil || errors.Is(err, context.Canceled) {
		return
	}
	text := strings.TrimSpace(err.Error())
	if text == "" {
		return
	}
	msg := loop.AssistantMessage{
		ID:         "msg_" + randomHex(16),
		Role:       loop.RoleAssistant,
		StopReason: loop.StopError,
		Content:    []any{loop.TextPart{Type: "text", Text: text}},
	}
	raw, marshalErr := loop.ToProtoBytes(msg)
	if marshalErr != nil {
		slog.Warn("run: encode error message failed", "session", sessionID, "error", marshalErr)
		return
	}
	if appendErr := s.sessions.AppendMessage(sessionID, types.AgentMessage{
		ID:   msg.ID,
		Role: string(loop.RoleAssistant),
		Data: raw,
	}); appendErr != nil {
		slog.Warn("run: persist error message failed", "session", sessionID, "error", appendErr)
	}
}
