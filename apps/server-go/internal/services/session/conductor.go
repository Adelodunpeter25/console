package session

import (
	"database/sql"
	"errors"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// ConductorFeature is the name the choice is saved under.
const ConductorFeature = "conductor"

// ConductorEnabled reports whether the Conductor experiment is on. It decides
// what may start; anything already started finishes either way.
func ConductorEnabled() bool {
	return utils.FeatureOr(utils.ConsoleStorageDir(), ConductorFeature, false)
}

func SetConductor(on bool) error {
	return utils.SetFeature(utils.ConsoleStorageDir(), ConductorFeature, on)
}

// ConductorOf returns the oldest of a project's conductor chats, or nil, and how
// many it has, those in the trash included.
func (s *Service) ConductorOf(projectID string) (first *types.SessionHeader, count int, err error) {
	var id sql.NullString
	err = s.manager.Global().QueryRow(`
		SELECT COUNT(*), (
			SELECT id FROM sessions
			WHERE project_id = ? AND conductor = 1 AND deleted_at IS NULL
			ORDER BY created_at LIMIT 1)
		FROM sessions WHERE project_id = ? AND conductor = 1`, projectID, projectID).Scan(&count, &id)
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
