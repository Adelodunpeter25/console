// What a pilot is set up with besides an ordinary session: the model of the
// sessions it starts.
package session

import (
	"database/sql"
	"errors"
)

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
