// Message operations: append.
package session

import (
	"crypto/sha256"
	"encoding/hex"
	"log/slog"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

func (s *Service) AppendMessage(sessionID string, msg types.AgentMessage) error {
	return s.AppendMessages(sessionID, []types.AgentMessage{msg})
}

// AppendMessages inserts messages transactionally; duplicates by id are
// ignored (INSERT OR IGNORE).
func (s *Service) AppendMessages(sessionID string, messages []types.AgentMessage) error {
	if len(messages) == 0 {
		return nil
	}
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	if !ok {
		slog.Warn("append messages: unknown session, messages not persisted",
			"session", sessionID, "count", len(messages))
		return nil
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}

	now := utils.NowMillis()
	images := s.imagesFor(sessionID, projectID)
	tx, err := conn.Begin()
	if err != nil {
		return err
	}
	inserted := 0
	userInserted := 0
	var addedMessages []string
	for _, msg := range messages {
		id := msg.ID
		if id == "" {
			sum := sha256.Sum256(msg.Data)
			id = hex.EncodeToString(sum[:])[:32]
		}
		added, err := insertMessage(tx, images, true, id, msg.Role, string(msg.Data), now)
		if err != nil {
			tx.Rollback()
			return err
		}
		if added {
			inserted++
			if msg.Role == "user" {
				userInserted++
			}
			addedMessages = append(addedMessages, id)
		}
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	// Only a user prompt is activity: streamed assistant/tool messages must
	// not reorder the sidebar while the user is reading the chat.
	s.recordMessages(sessionID, now, inserted, userInserted > 0)
	s.publishUpdated(sessionID)
	for _, added := range addedMessages {
		s.publishMessage(sessionID, added)
	}
	return nil
}

// AppendInterruptedResult stores the result a tool call never got because the
// server stopped, right after the assistant message that made the call. Nothing
// already stored changes. It does nothing when another message has followed
// meanwhile, since the result would then land out of order.
func (s *Service) AppendInterruptedResult(sessionID, assistantID string, msg types.AgentMessage) error {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return err
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}
	tx, err := conn.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	var lastID string
	var createdAt int64
	if err := tx.QueryRow(`SELECT id, created_at FROM messages ORDER BY rowid DESC LIMIT 1`).Scan(&lastID, &createdAt); err != nil {
		return err
	}
	if lastID != assistantID {
		return nil
	}
	// The call's own time: a later one would count the stopped hours as work.
	added, err := insertMessage(tx, nil, true, msg.ID, msg.Role, string(msg.Data), createdAt)
	if err != nil || !added {
		return err
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	s.recordMessages(sessionID, createdAt, 1, false)
	s.publishUpdated(sessionID)
	s.publishMessage(sessionID, msg.ID)
	return nil
}
