// Reading messages in split format for fast direct replay in agent runs.
package session

import (
	"database/sql"
	"errors"
	"log/slog"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/msgparts"
)

// StoredSplit holds a stored message's skeleton and raw parts for direct decoding
// without reassembling the monolithic JSON document.
type StoredSplit struct {
	ID        string
	Role      string
	CreatedAt int64
	RowID     int64
	Skeleton  string
	State     int
	Parts     []msgparts.Part
}

// SplitQuery narrows what LoadSplit reads. The zero value is the whole chat.
type SplitQuery struct {
	// AfterID skips everything up to and including this message.
	AfterID string
	// RecentPrompts reads only from the nth newest user row on.
	RecentPrompts int64
	// Images reads the image files. Without it an image's data is only its
	// reference, enough to count images but not to send them.
	Images bool
}

// ErrMessageGone is returned when the message a read should start after is no
// longer stored.
var ErrMessageGone = errors.New("message is no longer stored")

// LoadSplit reads messages in chronological order (oldest first) with their parts
// from the database and image store, bypassing JSON reconstruction.
func (s *Service) LoadSplit(sessionID string, q SplitQuery) ([]StoredSplit, error) {
	rows, err := s.manager.Global().Query(`
		SELECT id, project_id, deleted_at FROM sessions WHERE id = ?`, sessionID)
	if err != nil {
		return nil, err
	}
	var id string
	var projID sql.NullString
	var deletedAt sql.NullInt64
	found := false
	if rows.Next() {
		if err := rows.Scan(&id, &projID, &deletedAt); err != nil {
			rows.Close()
			return nil, err
		}
		found = true
	}
	rows.Close()
	if !found || deletedAt.Valid {
		return nil, nil
	}
	projectID := ""
	if projID.Valid {
		projectID = projID.String
	}

	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return nil, err
	}

	var from int64
	if q.AfterID != "" {
		err := conn.QueryRow(`SELECT rowid + 1 FROM messages WHERE id = ?`, q.AfterID).Scan(&from)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, ErrMessageGone
		}
		if err != nil {
			return nil, err
		}
	} else if q.RecentPrompts > 0 {
		if from, _, err = turnLowerBound(conn, q.RecentPrompts, 0); err != nil {
			return nil, err
		}
	}

	// Read chronological order (oldest first) for history replay.
	msgRows, err := conn.Query(
		`SELECT COALESCE(skeleton, ''), split_state, created_at, rowid, id, role FROM messages WHERE rowid >= ? ORDER BY rowid ASC`, from)
	if err != nil {
		return nil, err
	}

	type rawRow struct {
		createdAt int64
		rowid     int64
		id        string
		role      string
		skeleton  string
		state     int
	}

	var fetched []rawRow
	var needParts []string
	for msgRows.Next() {
		var r rawRow
		if err := msgRows.Scan(&r.skeleton, &r.state, &r.createdAt, &r.rowid, &r.id, &r.role); err != nil {
			msgRows.Close()
			return nil, err
		}
		fetched = append(fetched, r)
		if r.state == splitDone && r.skeleton != "" {
			needParts = append(needParts, r.id)
		}
	}
	err = msgRows.Err()
	// Close explicitly before querying message_parts on the single connection.
	msgRows.Close()
	if err != nil {
		return nil, err
	}

	var partsByID map[string][]msgparts.Part
	if len(needParts) > 0 {
		var err error
		partsByID, err = loadParts(conn, needParts)
		if err != nil {
			slog.Error("load split: message parts could not be read", "session", sessionID, "error", err)
			return nil, err
		}
	}

	images := s.imagesFor(sessionID, projectID)
	out := make([]StoredSplit, len(fetched))
	for i, r := range fetched {
		pList := partsByID[r.id]
		if !q.Images {
			refOnlyImages(pList)
		} else if len(pList) > 0 {
			if err := images.hydrate(pList); err != nil {
				slog.Error("load split: hydrating image files failed", "session", sessionID, "message", r.id, "error", err)
			}
		}
		out[i] = StoredSplit{
			ID:        r.id,
			Role:      r.role,
			CreatedAt: r.createdAt,
			RowID:     r.rowid,
			Skeleton:  r.skeleton,
			State:     r.state,
			Parts:     pList,
		}
	}
	return out, nil
}
