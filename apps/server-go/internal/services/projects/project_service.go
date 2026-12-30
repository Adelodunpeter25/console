// Project CRUD against the global DB.
package projects

import (
	"log/slog"
	"os"
	"slices"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

type ProjectService struct {
	manager *db.DB
	origin  string
}

func NewProjectService(manager *db.DB) *ProjectService {
	return &ProjectService{manager: manager}
}

// WithOrigin returns a copy that tags its published events with the writing
// device, so that device can skip its own echo.
func (s *ProjectService) WithOrigin(origin string) *ProjectService {
	if origin == "" {
		return s
	}
	clone := *s
	clone.origin = origin
	return &clone
}

type CreateProjectOptions struct {
	ID   string
	Name string
	Dir  string
}

func (s *ProjectService) Create(opts CreateProjectOptions) (types.ProjectInfo, error) {
	id := opts.ID
	if id == "" {
		id = utils.RandomID()
	}
	now := utils.NowMillis()
	_, err := s.manager.Global().Exec(`
		INSERT INTO projects (id, name, dir, created_at, updated_at)
		VALUES (?, ?, ?, ?, ?)
		ON CONFLICT(dir) DO UPDATE SET
			name = excluded.name,
			updated_at = excluded.updated_at
	`, id, opts.Name, opts.Dir, now, now)
	if err != nil {
		return types.ProjectInfo{}, err
	}
	info, err := s.GetByDir(opts.Dir)
	if err != nil {
		return types.ProjectInfo{}, err
	}
	events.PublishFrom(s.origin, events.EntityProject, info.ID, events.OpCreated, "")
	return info, nil
}

func scanProject(row interface{ Scan(...any) error }) (types.ProjectInfo, error) {
	var p types.ProjectInfo
	err := row.Scan(&p.ID, &p.Name, &p.Path, &p.CreatedAt, &p.UpdatedAt)
	return p, err
}

func (s *ProjectService) Get(projectID string) (types.ProjectInfo, error) {
	return scanProject(s.manager.Global().QueryRow(
		`SELECT id, name, dir, created_at, updated_at FROM projects WHERE id = ?`, projectID))
}

func (s *ProjectService) GetByDir(dir string) (types.ProjectInfo, error) {
	p, err := scanProject(s.manager.Global().QueryRow(
		`SELECT id, name, dir, created_at, updated_at FROM projects WHERE dir = ?`, dir))
	if err != nil {
		return p, err
	}
	return withProjectKey(p), nil
}

func (s *ProjectService) List() ([]types.ProjectInfo, error) {
	rows, err := s.manager.Global().Query(
		`SELECT id, name, dir, created_at, updated_at FROM projects ORDER BY updated_at DESC`)
	if err != nil {
		return nil, err
	}
	out := make([]types.ProjectInfo, 0)
	var stale []string
	for rows.Next() {
		p, err := scanProject(rows)
		if err != nil {
			rows.Close()
			return nil, err
		}
		// Only a definitive "does not exist" prunes: a transient stat
		// failure must not wipe a project that is merely unreachable.
		if _, err := os.Stat(p.Path); os.IsNotExist(err) {
			stale = append(stale, p.ID)
		}
		out = append(out, p)
	}
	err = rows.Err()
	rows.Close()
	if err != nil {
		return nil, err
	}
	staleIDs := make(map[string]bool, len(stale))
	for _, id := range stale {
		staleIDs[id] = true
		// A row pointing at a deleted directory cannot be opened, so it gets
		// the same cascade as Delete instead of haunting the picker.
		if _, err := s.Delete(id); err != nil {
			return nil, err
		}
	}
	kept := make([]types.ProjectInfo, 0, len(out)-len(stale))
	for _, p := range out {
		if !staleIDs[p.ID] {
			kept = append(kept, p)
		}
	}
	return withProjectKeys(kept), nil
}

// startersOf lists the sessions above those of a project, which list them among
// their own.
func (s *ProjectService) startersOf(projectID string) ([]string, error) {
	if !session.PilotEnabled() {
		return nil, nil
	}
	rows, err := s.manager.Global().Query(`
		WITH RECURSIVE above(id) AS (
			SELECT parent_session_id FROM sessions WHERE project_id = ? AND parent_session_id IS NOT NULL
			UNION
			SELECT s.parent_session_id FROM sessions s JOIN above a ON s.id = a.id WHERE s.parent_session_id IS NOT NULL
		) SELECT id FROM above`, projectID)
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

// Delete closes cached session connections, removes the project's storage
// tree, then clears the global index rows.
func (s *ProjectService) Delete(projectID string) (bool, error) {
	promptRows, err := s.manager.Global().Query(`SELECT id FROM saved_prompts WHERE project_id = ?`, projectID)
	if err != nil {
		return false, err
	}
	var promptIDs []string
	for promptRows.Next() {
		var id string
		if err := promptRows.Scan(&id); err != nil {
			promptRows.Close()
			return false, err
		}
		promptIDs = append(promptIDs, id)
	}
	err = promptRows.Err()
	promptRows.Close()
	if err != nil {
		return false, err
	}

	rows, err := s.manager.Global().Query(`SELECT id FROM sessions WHERE project_id = ?`, projectID)
	if err != nil {
		return false, err
	}
	var sessionIDs []string
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			rows.Close()
			return false, err
		}
		sessionIDs = append(sessionIDs, id)
	}
	err = rows.Err()
	rows.Close()
	if err != nil {
		return false, err
	}
	for _, id := range sessionIDs {
		s.manager.CloseSession(id)
	}

	os.RemoveAll(utils.ProjectStorageDir(s.manager.StorageDir(), projectID))

	if _, err := s.manager.Global().Exec(`DELETE FROM session_layouts WHERE session_id IN (SELECT id FROM sessions WHERE project_id = ?)`, projectID); err != nil {
		slog.Warn("delete project layouts failed", "project", projectID, "error", err)
	}
	if _, err := s.manager.Global().Exec(`DELETE FROM saved_prompts WHERE project_id = ?`, projectID); err != nil {
		slog.Warn("delete project prompts failed", "project", projectID, "error", err)
	}
	starters, err := s.startersOf(projectID)
	if err != nil {
		return false, err
	}
	pilotRows, err := s.manager.Global().Query(`SELECT session_id FROM pilot_projects WHERE project_id = ?`, projectID)
	if err != nil {
		return false, err
	}
	var pilotIDs []string
	for pilotRows.Next() {
		var id string
		if err := pilotRows.Scan(&id); err != nil {
			pilotRows.Close()
			return false, err
		}
		if !slices.Contains(sessionIDs, id) {
			pilotIDs = append(pilotIDs, id)
		}
	}
	err = pilotRows.Err()
	pilotRows.Close()
	if err != nil {
		return false, err
	}
	if _, err := s.manager.Global().Exec(`
		DELETE FROM pilot_projects WHERE project_id = ? OR session_id IN (SELECT id FROM sessions WHERE project_id = ?)`,
		projectID, projectID); err != nil {
		return false, err
	}
	// Nobody reads the reports for its sessions any more, and those still waiting
	// for a report from one hear that it is gone.
	if _, err := s.manager.Global().Exec(
		`DELETE FROM session_child_runs WHERE parent_session_id IN (SELECT id FROM sessions WHERE project_id = ?)`, projectID); err != nil {
		return false, err
	}
	if _, err := s.manager.Global().Exec(`
		UPDATE session_child_runs SET state = 'stopped', summary = 'Its project was deleted.', ended_at = ?
		WHERE ended_at IS NULL AND child_session_id IN (SELECT id FROM sessions WHERE project_id = ?)`, utils.NowMillis(), projectID); err != nil {
		return false, err
	}
	if _, err := s.manager.Global().Exec(`DELETE FROM sessions WHERE project_id = ?`, projectID); err != nil {
		return false, err
	}
	for _, id := range sessionIDs {
		s.manager.InvalidateProjectIDCache(id)
	}
	res, err := s.manager.Global().Exec(`DELETE FROM projects WHERE id = ?`, projectID)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		for _, id := range sessionIDs {
			events.PublishFrom(s.origin, events.EntitySession, id, events.OpDeleted, "")
		}
		for _, id := range starters {
			if !slices.Contains(sessionIDs, id) {
				events.PublishFrom(s.origin, events.EntitySessionChildren, id, events.OpUpdated, "")
			}
		}
		for _, id := range pilotIDs {
			events.PublishFrom(s.origin, events.EntitySession, id, events.OpUpdated, "")
		}
		for _, id := range promptIDs {
			events.PublishFrom(s.origin, events.EntityPrompt, id, events.OpDeleted, "")
		}
		events.PublishFrom(s.origin, events.EntityProject, projectID, events.OpDeleted, "")
	}
	return n > 0, nil
}
