// What a pilot is set up with besides an ordinary session: its projects and the
// model of the sessions it starts.
package session

import (
	"database/sql"
	"errors"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// PilotProjects lists a pilot's projects, its own folder first. The order never
// changes, so what the pilot is told of them stays the same.
func (s *Service) PilotProjects(sessionID string) ([]types.ProjectInfo, error) {
	rows, err := s.manager.Global().Query(`
		SELECT p.id, p.name, p.dir FROM sessions s
			JOIN projects p ON p.id = s.project_id OR p.id IN (SELECT project_id FROM pilot_projects WHERE session_id = s.id)
			LEFT JOIN pilot_projects l ON l.session_id = s.id AND l.project_id = p.id
		WHERE s.id = ? ORDER BY p.id IS NOT s.project_id, l.position`, sessionID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []types.ProjectInfo
	for rows.Next() {
		var p types.ProjectInfo
		if err := rows.Scan(&p.ID, &p.Name, &p.Path); err != nil {
			return nil, err
		}
		out = append(out, p)
	}
	return out, rows.Err()
}

// SetPilotProjects replaces a pilot's projects. Those it had keep their order,
// and new ones follow.
func (s *Service) SetPilotProjects(sessionID string, projectIDs []string) error {
	tx, err := s.manager.Global().Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	args := []any{sessionID}
	for _, id := range projectIDs {
		args = append(args, id)
	}
	if _, err := tx.Exec(
		`DELETE FROM pilot_projects WHERE session_id = ? AND project_id NOT IN (`+marks(len(projectIDs))+`)`, args...); err != nil {
		return err
	}
	for _, id := range projectIDs {
		if _, err := tx.Exec(`
			INSERT INTO pilot_projects (session_id, project_id, position)
			SELECT ?, ?, COALESCE(MAX(position) + 1, 0) FROM pilot_projects WHERE session_id = ?
			ON CONFLICT DO NOTHING`, sessionID, id, sessionID); err != nil {
			return err
		}
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return s.publishChildren(sessionID)
}

// publishChildren tells clients to look again at where the sessions that
// sessionID started are shown.
func (s *Service) publishChildren(sessionID string) error {
	rows, err := s.manager.Global().Query(
		`SELECT id FROM sessions WHERE parent_session_id = ? AND temporary = 0 AND deleted_at IS NULL`, sessionID)
	if err != nil {
		return err
	}
	var ids []string
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			rows.Close()
			return err
		}
		ids = append(ids, id)
	}
	err = rows.Err()
	rows.Close()
	for _, id := range ids {
		s.publishUpdated(id)
	}
	return err
}

// SessionModel is what the sessions a pilot starts run on, or "" for its own
// model.
func (s *Service) SessionModel(pilotID string) (provider, modelID string, err error) {
	err = s.manager.Global().QueryRow(
		`SELECT COALESCE(session_provider, ''), COALESCE(session_model_id, '') FROM sessions WHERE id = ?`, pilotID).Scan(&provider, &modelID)
	if errors.Is(err, sql.ErrNoRows) {
		return "", "", nil
	}
	return provider, modelID, err
}

func (s *Service) SetSessionModel(pilotID, provider, modelID string) error {
	if _, err := s.manager.Global().Exec(
		`UPDATE sessions SET session_provider = ?, session_model_id = ? WHERE id = ?`,
		nullString(provider), nullString(modelID), pilotID); err != nil {
		return err
	}
	s.publishUpdated(pilotID)
	return nil
}
