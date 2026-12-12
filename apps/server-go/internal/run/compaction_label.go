package run

import (
	"log/slog"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
)

// rememberCompactionLabel stores the divider waiting for real provider usage.
func (s *Service) rememberCompactionLabel(sessionID, messageID string, before int) {
	s.labelMu.Lock()
	defer s.labelMu.Unlock()
	if s.pendingLabel == nil {
		s.pendingLabel = map[string]compactionLabel{}
	}
	s.pendingLabel[sessionID] = compactionLabel{MessageID: messageID, Before: before}
}

// finalizeCompactionLabel replaces the provisional transcript label with the
// provider-reported prompt size of the first post-compaction turn. It runs
// inline in the event pump, so it never steals events from the live run.
func (s *Service) finalizeCompactionLabel(sessionID string, usage *loop.TurnUsage) {
	if usage == nil || usage.PromptTokens() <= 0 {
		return
	}
	s.labelMu.Lock()
	pending, ok := s.pendingLabel[sessionID]
	if ok {
		delete(s.pendingLabel, sessionID)
	}
	s.labelMu.Unlock()
	if !ok {
		return
	}
	label := formatCompactionLabel(pending.Before, usage.PromptTokens())
	msg := loop.UserMessage{Role: loop.RoleUser, Synthetic: true, Source: "compaction", WakeLabel: label}
	raw, err := loop.ToProtoBytes(msg)
	if err != nil {
		return
	}
	if s.sessions == nil {
		return
	}
	if err := s.sessions.UpdateMessage(sessionID, pending.MessageID, raw); err != nil {
		slog.Warn("update compaction label failed", "session", sessionID, "error", err)
		return
	}
	slog.Info("compaction label finalized", "session", sessionID, "before", pending.Before, "after", usage.PromptTokens())
}
