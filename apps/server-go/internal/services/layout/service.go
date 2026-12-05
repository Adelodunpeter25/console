package layout

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
)

type SessionLayout struct {
	SessionID  string `json:"sessionId"`
	Version    int    `json:"version"`
	LayoutJSON string `json:"layoutJson"`
	UpdatedAt  int64  `json:"updatedAt"`
}

type Service struct {
	manager *db.DB
	origin  string
}

func NewService(manager *db.DB) *Service {
	return &Service{manager: manager}
}

// ErrStaleLayout rejects a write based on a version older than the stored
// one. The client refetches the layout and retries from the current version.
var ErrStaleLayout = errors.New("layout version is stale")

// WithOrigin returns a copy that tags its published events with the writing
// device, so that device can skip its own echo.
func (s *Service) WithOrigin(origin string) *Service {
	if origin == "" {
		return s
	}
	clone := *s
	clone.origin = origin
	return &clone
}

func (s *Service) Get(sessionID string) (*SessionLayout, error) {
	if sessionID == "" {
		return nil, fmt.Errorf("sessionId is required")
	}
	var out SessionLayout
	out.SessionID = sessionID
	err := s.manager.Global().QueryRow(
		`SELECT version, layout_json, updated_at FROM session_layouts WHERE session_id = ?`,
		sessionID,
	).Scan(&out.Version, &out.LayoutJSON, &out.UpdatedAt)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	return &out, nil
}

func (s *Service) Put(sessionID string, version int, layoutJSON string) (*SessionLayout, error) {
	if sessionID == "" {
		return nil, fmt.Errorf("sessionId is required")
	}
	if layoutJSON == "" {
		return nil, fmt.Errorf("layoutJson is required")
	}
	// One chat's tab tree is a few KB. The cap keeps a runaway client from
	// filling the database, and the check keeps a corrupt write from becoming
	// the layout every device then restores.
	const maxLayoutBytes = 256 * 1024
	if len(layoutJSON) > maxLayoutBytes {
		return nil, fmt.Errorf("layoutJson exceeds %d bytes", maxLayoutBytes)
	}
	if !json.Valid([]byte(layoutJSON)) {
		return nil, fmt.Errorf("layoutJson must be valid JSON")
	}
	now := time.Now().UnixMilli()
	next, err := s.writeVersioned(sessionID, version, layoutJSON, now)
	if err != nil {
		return nil, err
	}
	events.PublishFrom(s.origin, events.EntityLayout, sessionID, events.OpUpdated, "")
	return &SessionLayout{
		SessionID:  sessionID,
		Version:    next,
		LayoutJSON: layoutJSON,
		UpdatedAt:  now,
	}, nil
}

// writeVersioned advances the stored layout version under one transaction.
// A positive base is the version the client wrote from: behind the stored
// version is a conflict, equal or ahead is accepted. A non-positive base
// means the client does not track versions, so the write is accepted like
// before. The conditional UPDATE turns a concurrent write into a conflict
// instead of a lost update.
func (s *Service) writeVersioned(sessionID string, base int, layoutJSON string, now int64) (int, error) {
	tx, err := s.manager.Global().Begin()
	if err != nil {
		return 0, err
	}
	defer tx.Rollback()

	var current int
	err = tx.QueryRow(`SELECT version FROM session_layouts WHERE session_id = ?`, sessionID).Scan(&current)
	if errors.Is(err, sql.ErrNoRows) {
		next := 1
		if base > 0 {
			next = base
		}
		res, err := tx.Exec(`
			INSERT INTO session_layouts (session_id, version, layout_json, updated_at)
			VALUES (?, ?, ?, ?)
			ON CONFLICT(session_id) DO NOTHING`,
			sessionID, next, layoutJSON, now)
		if err != nil {
			return 0, err
		}
		if n, _ := res.RowsAffected(); n == 0 {
			return 0, ErrStaleLayout
		}
		if err := tx.Commit(); err != nil {
			return 0, err
		}
		return next, nil
	}
	if err != nil {
		return 0, err
	}
	if base > 0 && base < current {
		return 0, ErrStaleLayout
	}
	next := current + 1
	res, err := tx.Exec(`
		UPDATE session_layouts SET version = ?, layout_json = ?, updated_at = ?
		WHERE session_id = ? AND version = ?`,
		next, layoutJSON, now, sessionID, current)
	if err != nil {
		return 0, err
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return 0, ErrStaleLayout
	}
	if err := tx.Commit(); err != nil {
		return 0, err
	}
	return next, nil
}
