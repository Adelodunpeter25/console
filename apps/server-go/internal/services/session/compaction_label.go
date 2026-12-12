package session

import (
	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/msgparts"
)

// publishMessageUpdated tells subscribed clients that a stored message body
// changed. It carries the canonical message bytes so an open transcript can
// replace a provisional compaction label in place.
func (s *Service) publishMessageUpdated(sessionID, messageID string, data json.RawMessage) {
	const maxInline = 8 << 10
	if len(data) > maxInline {
		data = nil
	}
	payload, err := json.Marshal(struct {
		SessionID string          `json:"sessionId"`
		Message   json.RawMessage `json:"message,omitempty"`
	}{SessionID: sessionID, Message: data})
	if err != nil {
		return
	}
	events.PublishFrom(s.origin, events.EntityMessage, messageID, events.OpUpdated, string(payload))
}

// UpdateMessage rewrites one stored message in place and publishes the change.
func (s *Service) UpdateMessage(sessionID, messageID string, data []byte) error {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return err
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}
	res, err := msgparts.Split(data)
	if err != nil {
		return err
	}
	skeleton, text, parts := string(res.Skeleton), res.Text, s.imagesFor(sessionID, projectID).externalize(res.Parts)
	tx, err := conn.Begin()
	if err != nil {
		return err
	}
	if _, err := tx.Exec(`UPDATE messages SET skeleton = ?, text = ? WHERE id = ?`, skeleton, text, messageID); err != nil {
		tx.Rollback()
		return err
	}
	if _, err := tx.Exec(`DELETE FROM message_parts WHERE message_id = ?`, messageID); err != nil {
		tx.Rollback()
		return err
	}
	if err := insertParts(tx, messageID, parts); err != nil {
		tx.Rollback()
		return err
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	s.publishMessageUpdated(sessionID, messageID, data)
	return nil
}
