// File change operations: record, get, clear session file changes.
package session

import (
	"database/sql"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// RecordFileChange inserts or updates a file change for a session.
func (s *Service) RecordFileChange(sessionID string, change types.SessionFileChange) error {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	if !ok {
		return nil
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}
	now := utils.NowMillis()
	toolCallID := ""
	if change.ToolCallID != nil {
		toolCallID = *change.ToolCallID
	}
	// A rewrite is only worth a bus event when what clients render actually
	// changed; the same tool call can record the same net diff twice.
	var priorStatus, priorUserMessageID, priorToolCallID string
	var priorAdditions, priorDeletions int
	var priorDiffText sql.NullString
	priorErr := conn.QueryRow(`
		SELECT status, additions, deletions, diff_text, user_message_id, tool_call_id
		FROM session_file_changes WHERE path = ? AND turn_index = ?`,
		change.Path, change.TurnIndex).Scan(&priorStatus, &priorAdditions, &priorDeletions, &priorDiffText, &priorUserMessageID, &priorToolCallID)
	if priorErr != nil && priorErr != sql.ErrNoRows {
		return priorErr
	}
	_, err = conn.Exec(`
		INSERT INTO session_file_changes (path, turn_index, user_message_id, tool_call_id, status, additions, deletions, diff_text, updated_at)
		VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
		ON CONFLICT(path, turn_index) DO UPDATE SET
			user_message_id = excluded.user_message_id,
			tool_call_id = excluded.tool_call_id,
			status = excluded.status,
			additions = excluded.additions,
			deletions = excluded.deletions,
			diff_text = excluded.diff_text,
			updated_at = excluded.updated_at`,
		change.Path, change.TurnIndex, change.UserMessageID, toolCallID, change.Status, change.Additions, change.Deletions,
		change.DiffText, now)
	if err != nil {
		return err
	}
	priorDiff := ""
	if priorDiffText.Valid {
		priorDiff = priorDiffText.String
	}
	newDiff := ""
	if change.DiffText != nil {
		newDiff = *change.DiffText
	}
	if priorErr == sql.ErrNoRows || priorStatus != change.Status || priorAdditions != change.Additions ||
		priorDeletions != change.Deletions || priorDiff != newDiff ||
		priorUserMessageID != change.UserMessageID || priorToolCallID != toolCallID {
		s.publishFileChanges(sessionID)
	}
	return nil
}

// GetSessionFileChanges retrieves file changes for a session.
// If turnIndex is >= 0, filters to that turn only; otherwise returns all changes.
func (s *Service) GetSessionFileChanges(sessionID string, turnIndex int) ([]types.SessionFileChange, error) {
	return s.getSessionFileChanges(sessionID, turnIndex, true)
}

// GetSessionFileChangesWithoutDiff returns the same rows and order as
// GetSessionFileChanges, leaving DiffText unset for clients that fetch a diff
// only when they expand a row.
func (s *Service) GetSessionFileChangesWithoutDiff(sessionID string, turnIndex int) ([]types.SessionFileChange, error) {
	return s.getSessionFileChanges(sessionID, turnIndex, false)
}

func (s *Service) getSessionFileChanges(sessionID string, turnIndex int, withDiff bool) ([]types.SessionFileChange, error) {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil {
		return nil, err
	}
	if !ok {
		return []types.SessionFileChange{}, nil
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return nil, err
	}

	cols := `path, turn_index, user_message_id, tool_call_id, status, additions, deletions, `
	if withDiff {
		cols += `diff_text, `
	}
	cols += `reviewed, updated_at`
	query := `SELECT ` + cols + ` FROM session_file_changes`
	var args []any
	if turnIndex >= 0 {
		query += ` WHERE turn_index = ?`
		args = append(args, turnIndex)
	}
	query += ` ORDER BY updated_at DESC`

	rows, err := conn.Query(query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	changes := make([]types.SessionFileChange, 0)
	for rows.Next() {
		var change types.SessionFileChange
		var diffText sql.NullString
		var reviewed int
		var toolCallID string
		targets := []any{&change.Path, &change.TurnIndex, &change.UserMessageID, &toolCallID, &change.Status,
			&change.Additions, &change.Deletions}
		if withDiff {
			targets = append(targets, &diffText)
		}
		targets = append(targets, &reviewed, &change.UpdatedAt)
		if err := rows.Scan(targets...); err != nil {
			return nil, err
		}
		if diffText.Valid {
			change.DiffText = &diffText.String
		}
		if toolCallID != "" {
			change.ToolCallID = &toolCallID
		}
		change.Reviewed = reviewed != 0
		changes = append(changes, change)
	}
	return changes, rows.Err()
}

// FileChangeSummary holds the aggregate totals shown in the bootstrap and
// summary responses.
type FileChangeSummary struct {
	Files     int64
	Additions int64
	Deletions int64
}

// GetFileChangeSummary totals the same rows as the changes list in one query.
// An empty (or unknown) session reports zero totals.
func (s *Service) GetFileChangeSummary(sessionID string, turnIndex int) (*FileChangeSummary, error) {
	summary := &FileChangeSummary{}
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return summary, err
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return nil, err
	}
	query := `SELECT COUNT(DISTINCT path), COALESCE(SUM(additions), 0), COALESCE(SUM(deletions), 0) FROM session_file_changes`
	var args []any
	if turnIndex >= 0 {
		query += ` WHERE turn_index = ?`
		args = append(args, turnIndex)
	}
	if err := conn.QueryRow(query, args...).Scan(&summary.Files, &summary.Additions, &summary.Deletions); err != nil {
		return nil, err
	}
	return summary, nil
}

// GetFileChangeDiff returns the diff of one (path, turnIndex) row. When
// turnIndex is negative it falls back to scanning the full changes list for
// the newest row with that path and a diff.
func (s *Service) GetFileChangeDiff(sessionID, path string, turnIndex int) (*string, error) {
	if turnIndex < 0 {
		changes, err := s.GetSessionFileChanges(sessionID, -1)
		if err != nil {
			return nil, err
		}
		for _, change := range changes {
			if change.Path == path && change.DiffText != nil {
				return change.DiffText, nil
			}
		}
		return nil, nil
	}
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return nil, err
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return nil, err
	}
	var diff sql.NullString
	err = conn.QueryRow(`SELECT diff_text FROM session_file_changes WHERE path = ? AND turn_index = ?`,
		path, turnIndex).Scan(&diff)
	if err == sql.ErrNoRows {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if !diff.Valid {
		return nil, nil
	}
	return &diff.String, nil
}

// SetFileChangeReviewed marks (or unmarks) a single (path, turnIndex) row as
// reviewed. Idempotent and scoped to the exact row so it can't accidentally
// affect a different turn's version of the same file.
func (s *Service) SetFileChangeReviewed(sessionID, path string, turnIndex int, reviewed bool) error {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	if !ok {
		return nil
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}
	reviewedInt := 0
	if reviewed {
		reviewedInt = 1
	}
	res, err := conn.Exec(
		`UPDATE session_file_changes SET reviewed = ? WHERE path = ? AND turn_index = ?`,
		reviewedInt, path, turnIndex)
	if err != nil {
		return err
	}
	if n, err := res.RowsAffected(); err == nil && n > 0 {
		s.publishFileChanges(sessionID)
	}
	return nil
}

// ClearSessionFileChanges removes all file changes for a session.
func (s *Service) ClearSessionFileChanges(sessionID string) error {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	if !ok {
		return nil
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}
	res, err := conn.Exec(`DELETE FROM session_file_changes`)
	if err != nil {
		return err
	}
	if n, err := res.RowsAffected(); err == nil && n > 0 {
		s.publishFileChanges(sessionID)
	}
	return nil
}
