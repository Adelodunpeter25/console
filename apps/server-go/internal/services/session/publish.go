// Bus publications for session writes. Every successful mutation reports
// here so connected clients never need to poll; reads stay silent.
package session

import (
	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
)

func publishSessionCreated(sessionID string) {
	events.Publish(events.EntitySession, sessionID, events.OpCreated, "")
}

func publishSessionUpdated(sessionID string) {
	events.Publish(events.EntitySession, sessionID, events.OpUpdated, "")
}

func publishSessionDeleted(sessionID string) {
	events.Publish(events.EntitySession, sessionID, events.OpDeleted, "")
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
func publishMessage(sessionID, messageID string, data json.RawMessage) {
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
	events.Publish(events.EntityMessage, messageID, events.OpCreated, string(payload))
}
