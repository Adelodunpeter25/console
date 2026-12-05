// Notification bus: services push events, the server-wide event bus fans them
// out. Notifications are live-only there, so a reconnect never re-shows an old
// banner.
package notification

import (
	"google.golang.org/protobuf/encoding/protojson"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

type Service struct{}

func NewService() *Service { return &Service{} }

func (s *Service) Push(event *consolev1.NotificationEvent) {
	if event == nil {
		return
	}
	raw, err := protojson.Marshal(event)
	if err != nil {
		return
	}
	id := event.SessionId
	if id == "" {
		id = event.Kind
	}
	events.PublishLive(events.EntityNotification, id, events.OpCreated, string(raw))
}
