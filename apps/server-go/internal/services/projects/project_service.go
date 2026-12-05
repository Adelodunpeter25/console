// Project CRUD against the global DB.
package projects

import (
	"os"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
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
	if err := s.pruneMissing(); err != nil {
		return nil, err
	}
	rows, err := s.manager.Global().Query(
		`SELECT id, name, dir, created_at, updated_at FROM projects ORDER BY updated_at DESC`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := make([]types.ProjectInfo, 0)
	for rows.Next() {
		p, err := scanProject(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, p)
	}
	if err := rows.Err(); err != nil {
		return nil, err
	}
	return withProjectKeys(out), nil
}

// pruneMissing deletes projects whose directory is gone (deleted, moved,
// unmounted) before the list is served — a row pointing at nothing cannot
// be opened, so it gets the same cascade as Delete instead of haunting the
// picker. Only a definitive "does not exist" prunes: a transient stat
// failure must not wipe a project that is merely unreachable.
func (s *ProjectService) pruneMissing() error {
	rows, err := s.manager.Global().Query(`SELECT id, dir FROM projects`)
	if err != nil {
		return err
	}
	var stale []string
	for rows.Next() {
		var id, dir string
		if err := rows.Scan(&id, &dir); err != nil {
			rows.Close()
			return err
		}
		if _, err := os.Stat(dir); os.IsNotExist(err) {
			stale = append(stale, id)
		}
	}
	err = rows.Err()
	rows.Close()
	if err != nil {
		return err
	}
	for _, id := range stale {
		if _, err := s.Delete(id); err != nil {
			return err
		}
	}
	return nil
}

// Delete closes cached session connections, removes the project's storage
// tree, then clears the global index rows.
func (s *ProjectService) Delete(projectID string) (bool, error) {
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

	_, _ = s.manager.Global().Exec(`DELETE FROM session_layouts WHERE session_id IN (SELECT id FROM sessions WHERE project_id = ?)`, projectID)
	if _, err := s.manager.Global().Exec(`DELETE FROM sessions WHERE project_id = ?`, projectID); err != nil {
		return false, err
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
		events.PublishFrom(s.origin, events.EntityProject, projectID, events.OpDeleted, "")
	}
	return n > 0, nil
}
