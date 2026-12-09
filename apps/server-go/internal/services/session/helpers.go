// Internal helper methods for session service.
package session

import (
	"database/sql"
	"github.com/MoeForge/moego/json"
)

// projectIDBySession returns the project id for a session and whether the
// session row exists at all. A session with no project (scratch) still
// "exists" (ok=true, id=""); ok=false means the id has no row in the
// global sessions table (deleted or never created). Mirrors
// getProjectIdBySessionId, whose callers all no-op on a missing session
// rather than treating it as an error.
func (s *Service) projectIDBySession(sessionID string) (id string, ok bool, err error) {
	if projectID, ok := s.manager.ProjectIDFromCache(sessionID); ok {
		return projectID, true, nil
	}
	var projectID sql.NullString
	err = s.manager.Global().QueryRow(
		`SELECT project_id FROM sessions WHERE id = ?`, sessionID).Scan(&projectID)
	if err == sql.ErrNoRows {
		return "", false, nil
	}
	if err != nil {
		return "", false, err
	}
	id = ""
	if projectID.Valid && projectID.String != "" && projectID.String != "scratch" {
		id = projectID.String
	}
	s.manager.CacheProjectID(sessionID, id)
	return id, true, nil
}

func (s *Service) recordMessages(sessionID string, now int64, count int, bumpUpdated bool) {
	query := `UPDATE sessions SET message_count = message_count + ? WHERE id = ?`
	args := []any{count, sessionID}
	if bumpUpdated {
		query = `UPDATE sessions SET updated_at = ?, message_count = message_count + ? WHERE id = ?`
		args = append([]any{now}, args...)
	}
	_, _ = s.manager.Global().Exec(query, args...)
}

// ProjectByDir is the exported wrapper for create/update project inference.
func (s *Service) ProjectByDir(dir string) (string, error) {
	return s.projectByDir(dir)
}

// projectByDir mirrors Projects.getProjectByDir: exact dir match, empty
// string when no project owns the directory.
func (s *Service) projectByDir(dir string) (string, error) {
	var id string
	err := s.manager.Global().QueryRow(
		`SELECT id FROM projects WHERE dir = ?`, dir).Scan(&id)
	if err == sql.ErrNoRows {
		return "", nil
	}
	if err != nil {
		return "", err
	}
	return id, nil
}

func derefString(p *string) string {
	if p == nil {
		return ""
	}
	return *p
}

func projectIDFrom(p *string) string {
	return derefString(p)
}

func jsonEncodeMessage(i int, data json.RawMessage) string {
	return jsonEncode(map[string]any{"index": i, "data": data})
}

func jsonEncode(v any) string {
	raw, _ := json.Marshal(v)
	return string(raw)
}
