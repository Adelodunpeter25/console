// A session together with the sessions below it, and what each one is doing.
package session

import (
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

const family = `WITH RECURSIVE family(id) AS (
	SELECT id FROM sessions WHERE id = ?
	UNION
	SELECT s.id FROM sessions s JOIN family f ON s.parent_session_id = f.id) `

// ChildStatus is one session below another. State is "" when no run of it was
// ever recorded. Input counts cached tokens too.
type ChildStatus struct {
	types.SessionHeader
	State, LastReport string
	Input, Output     int64
}

// Children lists the sessions below sessionID at every level, oldest first,
// leaving out those in the trash.
func (s *Service) Children(sessionID string) ([]ChildStatus, error) {
	rows, err := s.manager.Global().Query(family+`
		SELECT `+sessionColumns+` FROM sessions
		WHERE id IN (SELECT id FROM family) AND id <> ? AND deleted_at IS NULL ORDER BY created_at`, sessionID, sessionID)
	if err != nil {
		return nil, err
	}
	headers, err := scanSessionRows(rows)
	rows.Close()
	if err != nil {
		return nil, err
	}
	out := make([]ChildStatus, len(headers))
	index := make(map[string]*ChildStatus, len(headers))
	for i, header := range headers {
		out[i].SessionHeader = header
		index[header.ID] = &out[i]
	}
	rows, err = s.manager.Global().Query(family+`
		SELECT f.id,
			COALESCE((SELECT state FROM session_child_runs WHERE child_session_id = f.id ORDER BY started_at DESC, rowid DESC LIMIT 1), ''),
			COALESCE((SELECT summary FROM session_child_runs WHERE child_session_id = f.id AND ended_at IS NOT NULL ORDER BY started_at DESC, rowid DESC LIMIT 1), ''),
			COALESCE(u.input, 0), COALESCE(u.output, 0)
		FROM family f LEFT JOIN (
			SELECT session_id, SUM(input + cache_read + cache_write) AS input, SUM(output) AS output
			FROM usage_runs WHERE session_id IN (SELECT id FROM family) GROUP BY session_id) u ON u.session_id = f.id`, sessionID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	for rows.Next() {
		var id string
		var child ChildStatus
		if err := rows.Scan(&id, &child.State, &child.LastReport, &child.Input, &child.Output); err != nil {
			return nil, err
		}
		if known := index[id]; known != nil {
			known.State, known.LastReport, known.Input, known.Output = child.State, child.LastReport, child.Input, child.Output
		}
	}
	return out, rows.Err()
}

// Below lists the ids of the sessions below sessionID at every level.
func (s *Service) Below(sessionID string) ([]string, error) {
	rows, err := s.manager.Global().Query(family+`SELECT id FROM family WHERE id <> ?`, sessionID, sessionID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []string
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			return nil, err
		}
		out = append(out, id)
	}
	return out, rows.Err()
}

// RunState is State, except that a run nobody recorded still shows: active says
// whether the session is working now.
func (c ChildStatus) RunState(active bool) string {
	switch {
	case active && c.State != ChildWaiting:
		return ChildRunning
	case c.State == "":
		return "idle"
	}
	return c.State
}
