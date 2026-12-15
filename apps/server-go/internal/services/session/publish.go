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

// storedMessage is an inserted row waiting to be published after commit.
type storedMessage struct {
	id   string
	data json.RawMessage
}

// publishMessage carries the stored message body so another device can apply
// it without refetching the whole chat. SessionID rides in the payload
// because the envelope's id is the message id. Large bodies (tool results,
// render specs) are left out; the client refetches the session instead.
func (s *Service) publishMessage(sessionID, messageID string, data json.RawMessage) {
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
	events.PublishFrom(s.origin, events.EntityMessage, messageID, events.OpCreated, string(payload))
}
