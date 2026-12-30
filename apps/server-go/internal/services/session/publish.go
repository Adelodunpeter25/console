// Bus publications for session writes. Every successful mutation reports
// here so connected clients never need to poll; reads stay silent.
package session

import (
	"database/sql"
	"errors"
	"log/slog"
	"slices"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
)

func (s *Service) publishSession(op, sessionID string) {
	events.PublishFrom(s.origin, events.EntitySession, sessionID, op, "")
}

func (s *Service) publishCreated(sessionID string) {
	s.publishSession(events.OpCreated, sessionID)
}

// PublishUpdated tells clients to look at a session again.
func (s *Service) PublishUpdated(sessionID string) { s.publishUpdated(sessionID) }

func (s *Service) publishUpdated(sessionID string) {
	s.publishSession(events.OpUpdated, sessionID)
}

func (s *Service) publishDeleted(sessionID string) {
	s.publishSession(events.OpDeleted, sessionID)
}

// PublishChildren tells clients that what is below a session changed. Every
// session above it lists the same ones, so it is said for those too.
func (s *Service) PublishChildren(sessionID string) {
	if !PilotEnabled() {
		return
	}
	above, err := s.above(sessionID)
	if err != nil {
		slog.Warn("read sessions above failed", "session", sessionID, "error", err)
	}
	for _, id := range append([]string{sessionID}, above...) {
		events.PublishFrom(s.origin, events.EntitySessionChildren, id, events.OpUpdated, "")
	}
}

// PublishToStarters is PublishChildren for a session that was started by
// another: its own state changed.
func (s *Service) PublishToStarters(sessionID string) {
	if !PilotEnabled() {
		return
	}
	if parent, err := s.parentOf(sessionID); err != nil {
		slog.Warn("read parent session failed", "session", sessionID, "error", err)
	} else if parent != "" {
		s.PublishChildren(parent)
	}
}

func (s *Service) parentOf(sessionID string) (string, error) {
	var parent string
	err := s.manager.Global().QueryRow(
		`SELECT COALESCE(parent_session_id, '') FROM sessions WHERE id = ?`, sessionID).Scan(&parent)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}
	return parent, err
}

// above lists the sessions above one, nearest first.
func (s *Service) above(sessionID string) ([]string, error) {
	var out []string
	for id := sessionID; ; {
		parent, err := s.parentOf(id)
		if err != nil || parent == "" || parent == sessionID || slices.Contains(out, parent) {
			return out, err
		}
		out = append(out, parent)
		id = parent
	}
}

// publishFileChanges reports a session's recorded file changes changed, so
// open chats on other devices can refresh their chips at once. The id is the
// session's; clients refetch the rows.
func (s *Service) publishFileChanges(sessionID string) {
	events.PublishFrom(s.origin, events.EntitySessionFileChanges, sessionID, events.OpUpdated, "")
}

// publishMessage announces a stored message. The envelope's id is the message
// id, so the chat's id rides in the payload; no client reads the body here.
func (s *Service) publishMessage(sessionID, messageID string) {
	payload, err := json.Marshal(struct {
		SessionID string `json:"sessionId"`
	}{SessionID: sessionID})
	if err != nil {
		return
	}
	events.PublishFrom(s.origin, events.EntityMessage, messageID, events.OpCreated, string(payload))
}
