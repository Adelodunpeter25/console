// Fork operations: duplicate a session's history up to a message point.
//
// A fork is a pure logical copy: new id, same cwd/project/model, same
// worktree path (shared, never provisioned), messages through messageID
// inclusive and the file changes for those turns.
// Subagents, queued prompts, and run state are never copied.
package session

import (
	"database/sql"
	"errors"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// ErrForkSessionNotFound is returned when the source session is unknown
// or soft-deleted.
var ErrForkSessionNotFound = errors.New("session not found")

// ErrForkMessageNotFound is returned when messageID is empty or not part
// of the source session's history.
var ErrForkMessageNotFound = errors.New("message not found")

// Fork duplicates the source session through messageID (inclusive) into a
// new idle session and returns its header.
func (s *Service) Fork(sourceID, messageID string) (types.SessionHeader, error) {
	if messageID == "" {
		return types.SessionHeader{}, ErrForkMessageNotFound
	}
	src, err := s.Header(sourceID)
	if err != nil {
		return types.SessionHeader{}, err
	}
	if src == nil {
		return types.SessionHeader{}, ErrForkSessionNotFound
	}
	srcProject := projectIDFrom(src.ProjectID)
	srcConn, err := s.manager.Session(sourceID, srcProject)
	if err != nil {
		return types.SessionHeader{}, err
	}

	// History cutoff: every message up to messageID in rowid order.
	var cutoff int64
	err = srcConn.QueryRow(`SELECT rowid FROM messages WHERE id = ?`, messageID).Scan(&cutoff)
	if errors.Is(err, sql.ErrNoRows) {
		return types.SessionHeader{}, ErrForkMessageNotFound
	}
	if err != nil {
		return types.SessionHeader{}, err
	}
	rows, err := srcConn.Query(`SELECT id FROM messages WHERE role = 'user' AND rowid <= ?`, cutoff)
	if err != nil {
		return types.SessionHeader{}, err
	}
	userIDs := make(map[string]struct{})
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			rows.Close()
			return types.SessionHeader{}, err
		}
		userIDs[id] = struct{}{}
	}
	err = rows.Err()
	rows.Close()
	if err != nil {
		return types.SessionHeader{}, err
	}
	userCount := len(userIDs)
	var copied int
	if err := srcConn.QueryRow(`SELECT COUNT(*) FROM messages WHERE rowid <= ?`, cutoff).Scan(&copied); err != nil {
		return types.SessionHeader{}, err
	}

	// File changes for the copied turns: modern rows join on the copied
	// user message ids (one turn per user message, changes recorded under
	// that turn's user message id); legacy rows with no user message id
	// fall back to the turn-index cutoff.
	changeRows, err := srcConn.Query(
		`SELECT path, turn_index, user_message_id, tool_call_id, status, additions, deletions, diff_text, reviewed, updated_at FROM session_file_changes`)
	if err != nil {
		return types.SessionHeader{}, err
	}
	type changeRow struct {
		change   types.SessionFileChange
		reviewed int
	}
	changes := make([]changeRow, 0)
	for changeRows.Next() {
		var c types.SessionFileChange
		var diffText sql.NullString
		var reviewed int
		var toolCallID string
		if err := changeRows.Scan(&c.Path, &c.TurnIndex, &c.UserMessageID, &toolCallID,
			&c.Status, &c.Additions, &c.Deletions, &diffText, &reviewed,
			&c.UpdatedAt); err != nil {
			changeRows.Close()
			return types.SessionHeader{}, err
		}
		if diffText.Valid {
			v := diffText.String
			c.DiffText = &v
		}
		if toolCallID != "" {
			v := toolCallID
			c.ToolCallID = &v
		}
		keep := false
		if c.UserMessageID != "" {
			_, keep = userIDs[c.UserMessageID]
		} else if c.TurnIndex < userCount {
			keep = true
		}
		if keep {
			changes = append(changes, changeRow{change: c, reviewed: reviewed})
		}
	}
	if err := changeRows.Err(); err != nil {
		changeRows.Close()
		return types.SessionHeader{}, err
	}
	changeRows.Close()

	newID := utils.RandomID()
	now := utils.NowMillis()
	title := utils.TitleFirst("Fork of " + src.Title)

	if _, err := s.manager.Global().Exec(`
		INSERT INTO sessions
			(id, title, cwd, project_id, model_id, provider, message_count, status, approval_mode, thinking_level, created_at, updated_at,
				worktree_path, worktree_branch, worktree_repo, box_path, box_source, box_name)
		VALUES (?, ?, ?, ?, ?, ?, ?, 'idle', ?, ?, ?, ?,
			?, ?, ?, ?, ?, ?)`,
		newID, title, src.Cwd, src.ProjectID, src.ModelID, src.Provider,
		copied, src.ApprovalMode, src.ThinkingLevel, now, now,
		worktreeCol(src.Worktree, func(w *types.SessionWorktree) string { return w.Path }),
		worktreeCol(src.Worktree, func(w *types.SessionWorktree) string { return w.Branch }),
		worktreeCol(src.Worktree, func(w *types.SessionWorktree) string { return w.Repo }),
		boxCol(src.Box, func(b *types.SessionBox) string { return b.Path }),
		boxCol(src.Box, func(b *types.SessionBox) string { return b.Source }),
		boxCol(src.Box, func(b *types.SessionBox) string { return b.Name }),
	); err != nil {
		return types.SessionHeader{}, err
	}
	cleanupGlobal := func() {
		_, _ = s.manager.Global().Exec(`DELETE FROM sessions WHERE id = ?`, newID)
		s.manager.CloseSession(newID)
	}

	destConn, err := s.manager.Session(newID, srcProject)
	if err != nil {
		cleanupGlobal()
		return types.SessionHeader{}, err
	}
	if _, err := destConn.Exec(`
		INSERT INTO session_meta
			(id, title, cwd, project_id, model_id, provider, approval_mode, thinking_level, created_at, updated_at)
		VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
		title, src.Cwd, src.ProjectID, src.ModelID, src.Provider,
		src.ApprovalMode, src.ThinkingLevel, now, now,
	); err != nil {
		cleanupGlobal()
		return types.SessionHeader{}, err
	}

	tx, err := destConn.Begin()
	if err != nil {
		cleanupGlobal()
		return types.SessionHeader{}, err
	}
	if err := copyMessages(srcConn, tx, cutoff); err != nil {
		tx.Rollback()
		cleanupGlobal()
		return types.SessionHeader{}, err
	}
	for _, cr := range changes {
		toolCallID := ""
		if cr.change.ToolCallID != nil {
			toolCallID = *cr.change.ToolCallID
		}
		if _, err := tx.Exec(
			`INSERT INTO session_file_changes (path, turn_index, user_message_id, tool_call_id, status, additions, deletions, diff_text, reviewed, updated_at)
			VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
			cr.change.Path, cr.change.TurnIndex, cr.change.UserMessageID, toolCallID,
			cr.change.Status, cr.change.Additions, cr.change.Deletions,
			cr.change.DiffText, cr.reviewed, cr.change.UpdatedAt); err != nil {
			tx.Rollback()
			cleanupGlobal()
			return types.SessionHeader{}, err
		}
	}
	// Visual-card and attachment refs must resolve in the copy's own store.
	if err := s.CopyImagesInto(sourceID, newID); err != nil {
		tx.Rollback()
		cleanupGlobal()
		return types.SessionHeader{}, err
	}
	if err := tx.Commit(); err != nil {
		cleanupGlobal()
		return types.SessionHeader{}, err
	}

	return types.SessionHeader{
		ID: newID, Title: title, Cwd: src.Cwd, ProjectID: src.ProjectID,
		ModelID: src.ModelID, Provider: src.Provider,
		ApprovalMode: src.ApprovalMode, ThinkingLevel: src.ThinkingLevel,
		CreatedAt: now, UpdatedAt: now, MessageCount: copied,
		Status:   "idle",
		Worktree: src.Worktree,
		Box:      src.Box,
	}, nil
}

// copyMessages copies the stored rows through cutoff as they are, one at a time,
// so the fork keeps the source's order, ids and times without decoding anything.
func copyMessages(src *sql.DB, dst *sql.Tx, cutoff int64) error {
	if err := copyRows(src, dst, 6,
		`SELECT id, role, skeleton, text, split_state, created_at FROM messages WHERE rowid <= ? ORDER BY rowid`,
		`INSERT INTO messages (id, role, skeleton, text, split_state, created_at) VALUES (?, ?, ?, ?, ?, ?)`, cutoff); err != nil {
		return err
	}
	return copyRows(src, dst, 5,
		`SELECT p.message_id, p.slot, p.kind, p.meta, p.body FROM messages m JOIN message_parts p ON p.message_id = m.id WHERE m.rowid <= ?`,
		`INSERT INTO message_parts (message_id, slot, kind, meta, body) VALUES (?, ?, ?, ?, ?)`, cutoff)
}

func copyRows(src *sql.DB, dst *sql.Tx, columns int, read, write string, cutoff int64) error {
	rows, err := src.Query(read, cutoff)
	if err != nil {
		return err
	}
	defer rows.Close()
	insert, err := dst.Prepare(write)
	if err != nil {
		return err
	}
	defer insert.Close()
	values, targets := make([]any, columns), make([]any, columns)
	for i := range values {
		targets[i] = &values[i]
	}
	for rows.Next() {
		if err := rows.Scan(targets...); err != nil {
			return err
		}
		if _, err := insert.Exec(values...); err != nil {
			return err
		}
	}
	return rows.Err()
}

// CountWorktreeOwners reports how many session rows (any deleted state)
// claim worktreePath, excluding excludeID. Forks share one worktree path,
// so deletes must not pull the directory while another owner remains.
func (s *Service) CountWorktreeOwners(worktreePath, excludeID string) (int, error) {
	var n int
	err := s.manager.Global().QueryRow(
		`SELECT COUNT(*) FROM sessions WHERE worktree_path = ? AND id != ?`,
		worktreePath, excludeID).Scan(&n)
	return n, err
}
