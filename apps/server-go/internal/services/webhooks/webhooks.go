// Webhooks: generic event subscriptions an agent creates for its own session
// through console.webhooks.*. Rows live in the global DB so the public ingress
// route can match incoming events across all sessions and survive restarts.
package webhooks

import (
	"database/sql"
	"errors"
	"github.com/MoeForge/moego/regexp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
)

const (
	StatusActive  = "active"
	StatusPaused  = "paused"
	StatusDone    = "done"
	StatusExpired = "expired"
	StatusError   = "error"
)

var (
	ErrNotFound     = errors.New("webhook subscription not found")
	ErrUnauthorized = errors.New("webhook authentication failed")
	validTopic      = regexp.MustCompile("^[A-Za-z0-9._-]+$")
)

// Subscription is one generic webhook trigger bound to a session.
type Subscription struct {
	ID          string         `json:"id"`
	SessionID   string         `json:"sessionId"`
	Topic       string         `json:"topic"`
	Secret      string         `json:"secret"`
	Filter      map[string]any `json:"filter,omitempty"`
	Prompt      string         `json:"prompt"`
	Once        bool           `json:"once"`
	Status      string         `json:"status"`
	ExpiresAt   int64          `json:"expiresAt,omitempty"`
	LastFiredAt int64          `json:"lastFiredAt,omitempty"`
	FireCount   int64          `json:"fireCount"`
	LastError   string         `json:"lastError,omitempty"`
	CreatedAt   int64          `json:"createdAt"`
}

// Event is emitted whenever a webhook subscription changes state.
type Event struct {
	Type         string        `json:"type"`
	Subscription *Subscription `json:"subscription,omitempty"`
	ID           string        `json:"id,omitempty"`
	SessionID    string        `json:"sessionId,omitempty"`
}

type Service struct {
	db *sql.DB
}

func New(db *sql.DB) *Service {
	return &Service{db: db}
}

func (s *Service) emit(ev Event) {
	op := events.OpFor(ev.Type)
	// A one-shot subscription is deleted once it fires. Keep the fire payload
	// intact, but tell bus subscribers the row is gone.
	if ev.Type == "fired" && ev.Subscription != nil && ev.Subscription.Status == StatusDone {
		op = events.OpDeleted
	}
	events.PublishValue(events.EntityWebhook, ev.ID, op, ev)
}
