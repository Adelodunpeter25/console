// Session mutations beyond create/list/load: restore, permanent delete,
// field updates, status, subagents.
package session

import (
	"database/sql"
	"fmt"
	"github.com/MoeForge/moego/json"
	"os"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// ExpiredDeletedSessions lists soft-deleted session ids whose deleted_at is
// at or before the cutoff (unix millis), oldest first.
func (s *Service) ExpiredDeletedSessions(cutoffMillis int64) ([]string, error) {
	rows, err := s.manager.Global().Query(
		`SELECT id FROM sessions WHERE deleted_at IS NOT NULL AND deleted_at <= ? ORDER BY deleted_at ASC`,
		cutoffMillis)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	ids := make([]string, 0)
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			return nil, err
		}
		ids = append(ids, id)
	}
	return ids, rows.Err()
}

// ExpiredSettledSessions lists live session ids settled at or before the
// cutoff (unix millis), oldest first. A chat touched since the cutoff is
// skipped, and so is a pinned one: rows pinned and settled before the two
// became mutually exclusive are kept rather than swept.
func (s *Service) ExpiredSettledSessions(cutoffMillis int64) ([]string, error) {
	rows, err := s.manager.Global().Query(
		`SELECT id FROM sessions
		 WHERE settled_at IS NOT NULL AND deleted_at IS NULL AND pinned_at IS NULL
		   AND settled_at <= ? AND updated_at <= ?
		 ORDER BY settled_at ASC`,
		cutoffMillis, cutoffMillis)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	ids := make([]string, 0)
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			return nil, err
		}
		ids = append(ids, id)
	}
	return ids, rows.Err()
}

// Restore clears the soft-delete mark. It succeeds for any known id, even
// one that was not deleted.
func (s *Service) Restore(sessionID string) (bool, error) {
	res, err := s.manager.Global().Exec(
		`UPDATE sessions SET deleted_at = NULL WHERE id = ?`, sessionID)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		s.publishUpdated(sessionID)
	}
	return n > 0, nil
}

// PermanentDelete irreversibly removes an already soft-deleted session:
// per-session DB file, scratch working dir, then the index row. Returns false
// unless the session is soft-deleted.
func (s *Service) PermanentDelete(sessionID string) (bool, error) {
	var projectID sql.NullString
	var deletedAt sql.NullInt64
	err := s.manager.Global().QueryRow(
		`SELECT project_id, deleted_at FROM sessions WHERE id = ?`, sessionID,
	).Scan(&projectID, &deletedAt)
	if err == sql.ErrNoRows {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	if !deletedAt.Valid {
		return false, nil
	}

	s.manager.CloseSession(sessionID)

	storageDir := s.manager.StorageDir()
	if storageDir != ":memory:" {
		project := ""
		if projectID.Valid && projectID.String != "" && projectID.String != "scratch" {
			project = projectID.String
		}
		if project != "" {
			removeDbFile(utils.SessionDBPath(storageDir, project, sessionID))
			_ = os.RemoveAll(utils.SessionImagesDir(storageDir, project, sessionID))
			_ = os.RemoveAll(utils.SessionArtifactsDir(storageDir, project, sessionID))
		} else if found := findSessionDbFile(storageDir, sessionID); found != "" {
			removeDbFile(found)
			// The images and artifacts folders sit beside whichever database was found.
			prefix := strings.TrimSuffix(found, ".db")
			_ = os.RemoveAll(prefix + ".images")
			_ = os.RemoveAll(prefix + ".artifacts")
		} else {
			_ = os.RemoveAll(utils.SessionImagesDir(storageDir, "", sessionID))
			_ = os.RemoveAll(utils.SessionArtifactsDir(storageDir, "", sessionID))
		}
		// Cleanup scratch working directory for scratchpad sessions.
		// Safety: only delete under the scratch root.
		if project == "" {
			scratchRoot := filepath.Join(storageDir, "scratch")
			sessionDir := filepath.Join(scratchRoot, sessionID)
			if underDir(scratchRoot, sessionDir) {
				if st, err := os.Stat(sessionDir); err == nil && st.IsDir() {
					_ = os.RemoveAll(sessionDir)
				}
			}
		}
	}

	res, err := s.manager.Global().Exec(`DELETE FROM sessions WHERE id = ?`, sessionID)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		s.manager.InvalidateProjectIDCache(sessionID)
		_, _ = s.manager.Global().Exec(`DELETE FROM automations WHERE session_id = ?`, sessionID)
		_, _ = s.manager.Global().Exec(`DELETE FROM webhook_subscriptions WHERE session_id = ?`, sessionID)
		_, _ = s.manager.Global().Exec(`DELETE FROM session_layouts WHERE session_id = ?`, sessionID)
		_, _ = s.manager.Global().Exec(`DELETE FROM session_pull_requests WHERE session_id = ?`, sessionID)
		s.publishDeleted(sessionID)
	}
	return n > 0, nil
}

// removeDbFile removes a session DB: main file plus WAL sidecars.
func removeDbFile(dbPath string) {
	_ = os.Remove(dbPath)
	_ = os.Remove(dbPath + "-wal")
	_ = os.Remove(dbPath + "-shm")
}

// findSessionDbFile mirrors findSessionDbPath: scan project session dirs,
// then scratch, for an orphaned session DB file.
func findSessionDbFile(storageDir, sessionID string) string {
	projectsRoot := filepath.Join(storageDir, "projects")
	entries, err := os.ReadDir(projectsRoot)
	if err == nil {
		for _, e := range entries {
			if !e.IsDir() {
				continue
			}
			candidate := utils.SessionDBPath(storageDir, e.Name(), sessionID)
			if st, err := os.Stat(candidate); err == nil && !st.IsDir() {
				return candidate
			}
		}
	}
	if candidate := utils.ScratchSessionDBPath(storageDir, sessionID); statFile(candidate) {
		return candidate
	}
	return ""
}

func statFile(path string) bool {
	st, err := os.Stat(path)
	return err == nil && !st.IsDir()
}

// ensureScratchDir creates the sandboxed working dir a scratchpad session
// points at, but only when the path actually lives under this store's
// scratch root — an update must not mkdir an arbitrary client path.
func (s *Service) ensureScratchDir(cwd string) error {
	storageDir := s.manager.StorageDir()
	if cwd == "" || storageDir == ":memory:" {
		return nil
	}
	root := filepath.Join(storageDir, "scratch")
	if !underDir(root, cwd) {
		return nil
	}
	return os.MkdirAll(cwd, 0o755)
}

// underDir reports whether path is strictly nested inside root. Rejects
// root itself plus sibling/parent paths and anything that escapes via
// "..", so a crafted cwd can't be treated as scratch-owned.
func underDir(root, path string) bool {
	if root == "" || path == "" {
		return false
	}
	rel, err := filepath.Rel(root, path)
	if err != nil {
		return false
	}
	return rel != "." && rel != ".." && !strings.HasPrefix(rel, ".."+string(filepath.Separator))
}

// WorktreeOf returns the worktree a session owns, or nil when it owns
// none or the id is unknown. Unlike Header it sees soft-deleted rows —
// permanent delete runs on trashed sessions.
func (s *Service) WorktreeOf(sessionID string) (*types.SessionWorktree, error) {
	var wtPath, wtBranch, wtRepo sql.NullString
	err := s.manager.Global().QueryRow(
		`SELECT worktree_path, worktree_branch, worktree_repo FROM sessions WHERE id = ?`,
		sessionID,
	).Scan(&wtPath, &wtBranch, &wtRepo)
	if err == sql.ErrNoRows {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if !wtPath.Valid || wtPath.String == "" {
		return nil, nil
	}
	return &types.SessionWorktree{Path: wtPath.String, Branch: wtBranch.String, Repo: wtRepo.String}, nil
}

// BoxOf returns the box a session owns, including soft-deleted rows.
func (s *Service) BoxOf(sessionID string) (*types.SessionBox, error) {
	var path, source, name sql.NullString
	err := s.manager.Global().QueryRow(
		`SELECT box_path, box_source, box_name FROM sessions WHERE id = ?`,
		sessionID,
	).Scan(&path, &source, &name)
	if err == sql.ErrNoRows {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if !path.Valid || path.String == "" {
		return nil, nil
	}
	return &types.SessionBox{Path: path.String, Source: source.String, Name: name.String}, nil
}

// Header returns the indexed header, or nil for unknown/deleted sessions.
func (s *Service) Header(sessionID string) (*types.SessionHeader, error) {
	h, err := s.HeaderIncludingDeleted(sessionID)
	if err != nil || h == nil || h.DeletedAt != nil {
		return nil, err
	}
	return h, nil
}

// HeaderIncludingDeleted returns the indexed header even for a
// soft-deleted (trashed) session; nil for an unknown id.
func (s *Service) HeaderIncludingDeleted(sessionID string) (*types.SessionHeader, error) {
	rows, err := s.manager.Global().Query(`
		SELECT id, title, cwd, project_id, model_id, provider, approval_mode,
			thinking_level, pinned_at, settled_at, snoozed_until, created_at, updated_at, message_count, status, deleted_at,
			worktree_path, worktree_branch, worktree_repo, box_path, box_source, box_name, last_activity_at, last_read_at
		FROM sessions WHERE id = ?`, sessionID)
	if err != nil {
		return nil, err
	}
	headers, err := scanSessionRows(rows)
	rows.Close()
	if err != nil {
		return nil, err
	}
	if len(headers) == 0 {
		return nil, nil
	}
	return &headers[0], nil
}

// UpdateModel updates session_meta (when the DB file
// exists, to avoid materializing empty DBs) plus the global index.
func (s *Service) UpdateModel(sessionID, modelID, provider string) error {
	projectID, _, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	now := utils.NowMillis()
	if s.sessionDBExists(sessionID, projectID) {
		conn, err := s.manager.Session(sessionID, projectID)
		if err != nil {
			return err
		}
		if _, err := conn.Exec(
			`UPDATE session_meta SET model_id = ?, provider = ?, updated_at = ? WHERE id = 1`,
			modelID, provider, now); err != nil {
			return err
		}
	}
	_, err = s.manager.Global().Exec(
		`UPDATE sessions SET model_id = ?, provider = ?, updated_at = ? WHERE id = ?`,
		modelID, provider, now, sessionID)
	if err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return nil
}

// UpdateCwd does meta + index writes, then file
// relocation when project ownership changes (never clobbers).
//
// projectGiven separates the three cases that a *string alone cannot:
// absent (false) keeps the current link, an explicit null (true + nil)
// clears it into a scratchpad, and a value (true) sets it.
func (s *Service) UpdateCwd(sessionID, cwd string, newProjectID *string, projectGiven bool) error {
	oldProjectID, _, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	target := oldProjectID
	if projectGiven {
		target = ""
		if newProjectID != nil {
			target = normalizeProjectID(*newProjectID)
		}
	}
	now := utils.NowMillis()
	trimmed := strings.TrimSpace(cwd)
	// A project-linked update must land on a directory that exists — the
	// usual way a session ends up pointing at a ghost is a project whose
	// folder was deleted after registration.
	if target != "" && trimmed != "" {
		if _, err := os.Stat(trimmed); err != nil {
			return fmt.Errorf("%w: %s", ErrCwdMissing, trimmed)
		}
	}
	// A scratchpad session's cwd is its sandboxed dir, which Create makes
	// on the create path only. Clients that clear the project on an
	// existing session (the desktop's "No Folder" sends an explicit null)
	// hand us the path themselves, so make it here too — otherwise every
	// terminal spawned for that session fails the cwd check in Spawn.
	if target == "" {
		if err := s.ensureScratchDir(trimmed); err != nil {
			return err
		}
	}
	var targetNull sql.NullString
	if target != "" {
		targetNull = sql.NullString{String: target, Valid: true}
	}

	if s.sessionDBExists(sessionID, oldProjectID) {
		conn, err := s.manager.Session(sessionID, oldProjectID)
		if err != nil {
			return err
		}
		if _, err := conn.Exec(
			`UPDATE session_meta SET cwd = ?, project_id = ?, updated_at = ? WHERE id = 1`,
			trimmed, targetNull, now); err != nil {
			return err
		}
	}
	if _, err := s.manager.Global().Exec(
		`UPDATE sessions SET cwd = ?, project_id = ?, updated_at = ? WHERE id = ?`,
		trimmed, targetNull, now, sessionID); err != nil {
		return err
	}
	if oldProjectID != target {
		s.manager.InvalidateProjectIDCache(sessionID)
	}

	if s.manager.StorageDir() != ":memory:" && oldProjectID != target {
		s.manager.CloseSession(sessionID)
		storageDir := s.manager.StorageDir()
		from := scratchOrProjectPath(storageDir, oldProjectID, sessionID)
		to := scratchOrProjectPath(storageDir, target, sessionID)
		if relocateSessionDb(from, to) {
			// The images live beside the database; they must travel with it, or
			// every image in the session would read back as missing.
			relocateImagesDir(
				utils.SessionImagesDir(storageDir, oldProjectID, sessionID),
				utils.SessionImagesDir(storageDir, target, sessionID))
			relocateImagesDir(
				utils.SessionArtifactsDir(storageDir, oldProjectID, sessionID),
				utils.SessionArtifactsDir(storageDir, target, sessionID))
		}
	}
	s.publishUpdated(sessionID)
	return nil
}

// relocateImagesDir moves a session's image folder, never clobbering an
// existing destination. A missing source is fine: most sessions have no images.
func relocateImagesDir(from, to string) {
	if from == to {
		return
	}
	if info, err := os.Lstat(from); err != nil || !info.IsDir() {
		return
	}
	if _, err := os.Lstat(to); err == nil {
		return
	}
	if err := os.MkdirAll(filepath.Dir(to), 0o755); err != nil {
		return
	}
	_ = os.Rename(from, to)
}

// normalizeProjectID normalizes a project id: empty/"scratch" means no project.
func normalizeProjectID(p string) string {
	if p == "" || p == "scratch" {
		return ""
	}
	return p
}

func scratchOrProjectPath(storageDir, projectID, sessionID string) string {
	if projectID == "" {
		return utils.ScratchSessionDBPath(storageDir, sessionID)
	}
	return utils.SessionDBPath(storageDir, projectID, sessionID)
}

// sessionDBExists reports whether the per-session DB file is already
// materialized.
func (s *Service) sessionDBExists(sessionID, projectID string) bool {
	if s.manager.StorageDir() == ":memory:" {
		return false
	}
	return statFile(scratchOrProjectPath(s.manager.StorageDir(), projectID, sessionID))
}

// relocateSessionDb moves a session DB file (plus WAL sidecars), never
// clobbering an existing destination.
func relocateSessionDb(fromPath, toPath string) bool {
	if fromPath == toPath || !statFile(fromPath) || statFile(toPath) {
		return false
	}
	moved := false
	for _, suffix := range []string{"", "-wal", "-shm"} {
		src := fromPath + suffix
		if !statFile(src) {
			continue
		}
		dst := toPath + suffix
		if statFile(dst) {
			continue
		}
		if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
			continue
		}
		if err := os.Rename(src, dst); err == nil {
			moved = true
		}
	}
	return moved
}

// UpdateWorktree mirrors UpdateCwd but also stamps the worktree ownership
// columns. Used to convert a plain session in place into a worktree session
// (no project relocation — the session keeps its existing project_id).
func (s *Service) UpdateWorktree(sessionID, cwd, branch, repo string) error {
	projectID, _, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	now := utils.NowMillis()
	trimmed := strings.TrimSpace(cwd)

	if s.sessionDBExists(sessionID, projectID) {
		conn, err := s.manager.Session(sessionID, projectID)
		if err != nil {
			return err
		}
		if _, err := conn.Exec(
			`UPDATE session_meta SET cwd = ?, updated_at = ? WHERE id = 1`,
			trimmed, now); err != nil {
			return err
		}
	}
	_, err = s.manager.Global().Exec(
		`UPDATE sessions SET cwd = ?, worktree_path = ?, worktree_branch = ?, worktree_repo = ?, updated_at = ? WHERE id = ?`,
		trimmed, trimmed, branch, repo, now, sessionID)
	if err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return nil
}

// UpdateBox re-points a session at its box after provisioning. The session
// keeps its project link; only its working directory and box columns change.
func (s *Service) UpdateBox(sessionID string, b types.SessionBox) error {
	projectID, _, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	now := utils.NowMillis()
	if s.sessionDBExists(sessionID, projectID) {
		conn, err := s.manager.Session(sessionID, projectID)
		if err != nil {
			return err
		}
		if _, err := conn.Exec(
			`UPDATE session_meta SET cwd = ?, updated_at = ? WHERE id = 1`,
			b.Path, now); err != nil {
			return err
		}
	}
	_, err = s.manager.Global().Exec(
		`UPDATE sessions SET cwd = ?, box_path = ?, box_source = ?, box_name = ?, updated_at = ? WHERE id = ?`,
		b.Path, b.Path, b.Source, b.Name, now, sessionID)
	if err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return nil
}

// UpdateApprovalMode updates a session's approval mode.
func (s *Service) UpdateApprovalMode(sessionID, approvalMode string) error {
	projectID, _, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	now := utils.NowMillis()
	if s.sessionDBExists(sessionID, projectID) {
		conn, err := s.manager.Session(sessionID, projectID)
		if err != nil {
			return err
		}
		if _, err := conn.Exec(
			`UPDATE session_meta SET approval_mode = ?, updated_at = ? WHERE id = 1`,
			approvalMode, now); err != nil {
			return err
		}
	}
	_, err = s.manager.Global().Exec(
		`UPDATE sessions SET approval_mode = ?, updated_at = ? WHERE id = ?`,
		approvalMode, now, sessionID)
	if err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return nil
}

// UpdateThinkingLevel persists the user-selected thinking level for a session.
func (s *Service) UpdateThinkingLevel(sessionID, thinkingLevel string) error {
	projectID, _, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	now := utils.NowMillis()
	if s.sessionDBExists(sessionID, projectID) {
		conn, err := s.manager.Session(sessionID, projectID)
		if err != nil {
			return err
		}
		if _, err := conn.Exec(
			`UPDATE session_meta SET thinking_level = ?, updated_at = ? WHERE id = 1`,
			thinkingLevel, now); err != nil {
			return err
		}
	}
	_, err = s.manager.Global().Exec(
		`UPDATE sessions SET thinking_level = ?, updated_at = ? WHERE id = ?`,
		thinkingLevel, now, sessionID)
	if err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return nil
}

// SetPinned pins (now) or unpins (NULL) a session. Pinning reorders the
// list without touching updated_at, and unsettles: pinned and settled are
// mutually exclusive.
func (s *Service) SetPinned(sessionID string, pinned bool) error {
	if pinned {
		_, err := s.manager.Global().Exec(
			`UPDATE sessions SET pinned_at = ?, settled_at = NULL, snoozed_until = NULL WHERE id = ?`,
			utils.NowMillis(), sessionID)
		if err != nil {
			return err
		}
		s.publishUpdated(sessionID)
		return nil
	}
	_, err := s.manager.Global().Exec(
		`UPDATE sessions SET pinned_at = NULL WHERE id = ?`, sessionID)
	if err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return nil
}

// UpdateStatus sets the indexed status (used for the working→done settle
// fixup on read, mirroring SessionService.getSession).
func (s *Service) UpdateStatus(sessionID, status string) error {
	_, err := s.manager.Global().Exec(
		`UPDATE sessions SET status = ?, updated_at = ? WHERE id = ?`,
		status, utils.NowMillis(), sessionID)
	if err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return nil
}

// UpdateStatusOnly sets the indexed status without touching updated_at. Read
// paths that settle a stale working chat use this: a GET must not reorder the
// sidebar, whose sort key is updated_at.
func (s *Service) UpdateStatusOnly(sessionID, status string) error {
	_, err := s.manager.Global().Exec(
		`UPDATE sessions SET status = ? WHERE id = ?`,
		status, sessionID)
	if err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return nil
}

// GetSubagents returns live (running) subagents
// only, empty for unknown sessions.
func (s *Service) GetSubagents(sessionID string) ([]types.SubagentInfo, error) {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil {
		return nil, err
	}
	if !ok {
		return []types.SubagentInfo{}, nil
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return nil, err
	}
	rows, err := conn.Query(`
		SELECT id, parent_tool_call_id, name, role, prompt, current_turn,
			status, summary, error, activities, created_at, updated_at
		FROM session_subagents WHERE status = 'running' ORDER BY created_at ASC`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := make([]types.SubagentInfo, 0)
	for rows.Next() {
		var info types.SubagentInfo
		var summary, errText sql.NullString
		var activities string
		if err := rows.Scan(&info.SubagentID, &info.ParentToolCallID, &info.Name,
			&info.Role, &info.Prompt, &info.CurrentTurn, &info.Status,
			&summary, &errText, &activities, &info.CreatedAt, &info.UpdatedAt); err != nil {
			return nil, err
		}
		if summary.Valid {
			info.Summary = &summary.String
		}
		if errText.Valid {
			info.Error = &errText.String
		}
		info.Activities = []types.SubagentActivityItem{}
		if activities != "" {
			var parsed []types.SubagentActivityItem
			if err := json.Unmarshal([]byte(activities), &parsed); err == nil {
				info.Activities = parsed
			}
		}
		out = append(out, info)
	}
	return out, rows.Err()
}
