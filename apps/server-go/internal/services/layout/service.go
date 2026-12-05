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
}

func NewService(manager *db.DB) *Service {
	return &Service{manager: manager}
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
	if version <= 0 {
		version = 1
	}
	now := time.Now().UnixMilli()
	if _, err := s.manager.Global().Exec(`
		INSERT INTO session_layouts (session_id, version, layout_json, updated_at)
		VALUES (?, ?, ?, ?)
		ON CONFLICT(session_id) DO UPDATE SET
			version = excluded.version,
			layout_json = excluded.layout_json,
			updated_at = excluded.updated_at`,
		sessionID, version, layoutJSON, now,
	); err != nil {
		return nil, err
	}
	events.Publish(events.EntityLayout, sessionID, events.OpUpdated, "")
	return &SessionLayout{
		SessionID:  sessionID,
		Version:    version,
		LayoutJSON: layoutJSON,
		UpdatedAt:  now,
	}, nil
}
