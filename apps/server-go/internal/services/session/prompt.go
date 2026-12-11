// Prompt state: the frozen system prompt a session's cached prefix was built
// from, and the prompt sections the model has been shown. Kept so a server
// restart resumes the same prefix instead of rebuilding it from disk.
package session

import (
	"database/sql"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

func (s *Service) SavePrompt(sessionID, state string) error {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return err
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}
	_, err = conn.Exec(
		`INSERT INTO session_prompt (id, state, updated_at) VALUES (1, ?, ?)
		 ON CONFLICT(id) DO UPDATE SET state = excluded.state, updated_at = excluded.updated_at`,
		state, utils.NowMillis())
	return err
}

// LoadPrompt returns the saved state, or "" when there is none.
func (s *Service) LoadPrompt(sessionID string) (string, error) {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return "", err
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return "", err
	}
	var state string
	if err := conn.QueryRow(`SELECT state FROM session_prompt WHERE id = 1`).Scan(&state); err != nil {
		if err == sql.ErrNoRows {
			return "", nil
		}
		return "", err
	}
	return state, nil
}

func (s *Service) ClearPrompt(sessionID string) error {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return err
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}
	_, err = conn.Exec(`DELETE FROM session_prompt`)
	return err
}
