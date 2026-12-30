package session

import (
	"database/sql"
	"errors"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// PilotFeature is the name the choice is saved under.
const PilotFeature = "pilot"

// PilotEnabled reports whether the Pilot experiment is on. It decides
// what may start; anything already started finishes either way.
func PilotEnabled() bool {
	return utils.FeatureOr(utils.ConsoleStorageDir(), PilotFeature, false)
}

func SetPilot(on bool) error {
	return utils.SetFeature(utils.ConsoleStorageDir(), PilotFeature, on)
}

// PilotOf returns the oldest pilot chat of this project alone, or nil, and how
// many it has, those in the trash included.
func (s *Service) PilotOf(projectID string) (first *types.SessionHeader, count int, err error) {
	var id sql.NullString
	err = s.manager.Global().QueryRow(`
		SELECT COUNT(*), (
			SELECT id FROM sessions
			WHERE project_id = ? AND pilot = 1 AND deleted_at IS NULL
				AND (SELECT COUNT(*) FROM pilot_projects l WHERE l.session_id = sessions.id) <= 1
			ORDER BY created_at LIMIT 1)
		FROM sessions WHERE project_id = ? AND pilot = 1`, projectID, projectID).Scan(&count, &id)
	if err != nil || !id.Valid {
		return nil, count, err
	}
	first, err = s.Header(id.String)
	return first, count, err
}

// LatestModel returns what the project's most recent chat runs on, or the most
// recent chat of any project when it has none. All are empty without any chat.
func (s *Service) LatestModel(projectID string) (modelID, provider string, thinking *string, err error) {
	var level sql.NullString
	err = s.manager.Global().QueryRow(`
		SELECT model_id, provider, thinking_level FROM sessions
		WHERE deleted_at IS NULL AND temporary = 0
		ORDER BY project_id IS ? DESC, updated_at DESC LIMIT 1`, projectID).Scan(&modelID, &provider, &level)
	if errors.Is(err, sql.ErrNoRows) {
		return "", "", nil, nil
	}
	if level.String != "" {
		thinking = &level.String
	}
	return modelID, provider, thinking, err
}
