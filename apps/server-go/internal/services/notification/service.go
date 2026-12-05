// Notification bus: services push events, the SSE route fans them out.
package notification

import (
	"sync"

	"google.golang.org/protobuf/encoding/protojson"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

type Service struct {
	mu   sync.Mutex
	subs map[chan *consolev1.NotificationEvent]bool
}

func NewService() *Service {
	return &Service{subs: make(map[chan *consolev1.NotificationEvent]bool)}
}

func (s *Service) Push(event *consolev1.NotificationEvent) {
	if event != nil {
		// Also mirror the event on the server-wide bus: desktop no longer
		// opens this per-feature stream. Live-only, so a reconnect never
		// re-shows an old banner.
		if raw, err := protojson.Marshal(event); err == nil {
			id := event.SessionId
			if id == "" {
				id = event.Kind
			}
			events.PublishLive(events.EntityNotification, id, events.OpCreated, string(raw))
		}
	}
	s.mu.Lock()
	subs := make([]chan *consolev1.NotificationEvent, 0, len(s.subs))
	for ch := range s.subs {
		subs = append(subs, ch)
	}
	s.mu.Unlock()
	for _, ch := range subs {
		select {
		case ch <- event:
		default:
		}
	}
}

func (s *Service) Subscribe() chan *consolev1.NotificationEvent {
	ch := make(chan *consolev1.NotificationEvent, 64)
	s.mu.Lock()
	s.subs[ch] = true
	s.mu.Unlock()
	return ch
}

func (s *Service) Unsubscribe(ch chan *consolev1.NotificationEvent) {
	s.mu.Lock()
	delete(s.subs, ch)
	s.mu.Unlock()
}
