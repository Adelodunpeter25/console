// Bus publications for session writes. Every successful mutation reports
// here so connected clients never need to poll; reads stay silent.
package session

import (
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
