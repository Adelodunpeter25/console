// Reusable prompts against the global DB.
package prompt

import (
	"database/sql"
	"errors"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

var (
	ErrNotFound       = errors.New("Prompt not found.")
	ErrNameExists     = errors.New("A prompt with that name already exists.")
	ErrProjectMissing = errors.New("Project not found.")
)

// Prompt is one saved snippet. An empty ProjectID means it is global.
type Prompt struct {
	ID        string
	Name      string
	Content   string
	Enabled   bool
	CreatedAt int64
	UpdatedAt int64
	ProjectID string
}

// Update carries only the fields the caller wants to change. A present but
// empty ProjectID makes the prompt global.
type Update struct {
	Name      *string
	Content   *string
	Enabled   *bool
	ProjectID *string
}

type Service struct {
	manager *db.DB
}

func NewService(manager *db.DB) *Service {
	return &Service{manager: manager}
}

const columns = `id, name, content, enabled, created_at, updated_at, project_id`

type rowScanner interface {
	Scan(dest ...any) error
}

func scanPrompt(row rowScanner) (*Prompt, error) {
	var p Prompt
	var enabled int
	var projectID sql.NullString
	if err := row.Scan(&p.ID, &p.Name, &p.Content, &enabled, &p.CreatedAt, &p.UpdatedAt, &projectID); err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			return nil, ErrNotFound
		}
		return nil, err
	}
	p.Enabled = enabled != 0
	p.ProjectID = projectID.String
	return &p, nil
}

// List returns all prompts when projectID is empty, otherwise global prompts
// and the prompts scoped to that project.
func (s *Service) List(projectID string) ([]Prompt, error) {
	projectID = strings.TrimSpace(projectID)
	if projectID != "" {
		if err := s.checkProject(projectID); err != nil {
			return nil, err
		}
	}
	query := `SELECT ` + columns + ` FROM saved_prompts`
	args := []any{}
	if projectID != "" {
		query += ` WHERE project_id IS NULL OR project_id = ?`
		args = append(args, projectID)
	}
	query += ` ORDER BY created_at, name`
	rows, err := s.manager.Global().Query(query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]Prompt, 0)
	for rows.Next() {
		p, err := scanPrompt(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, *p)
	}
	return out, rows.Err()
}

func (s *Service) Get(id string) (*Prompt, error) {
	return scanPrompt(s.manager.Global().QueryRow(
		`SELECT `+columns+` FROM saved_prompts WHERE id = ?`, id))
}

func cleanName(name string) (string, error) {
	name = strings.TrimSpace(name)
	if name == "" {
		return "", errors.New("Field 'name' is required.")
	}
	return name, nil
}

func cleanContent(content string) (string, error) {
	content = strings.TrimSpace(content)
	if content == "" {
		return "", errors.New("Field 'content' is required.")
	}
	return content, nil
}

func (s *Service) checkProject(id string) error {
	var count int
	if err := s.manager.Global().QueryRow(
		`SELECT COUNT(*) FROM projects WHERE id = ?`, id,
	).Scan(&count); err != nil {
		return err
	}
	if count == 0 {
		return ErrProjectMissing
	}
	return nil
}

func (s *Service) Create(name, content, projectID string) (*Prompt, error) {
	name, err := cleanName(name)
	if err != nil {
		return nil, err
	}
	content, err = cleanContent(content)
	if err != nil {
		return nil, err
	}
	projectID = strings.TrimSpace(projectID)
	if projectID != "" {
		if err := s.checkProject(projectID); err != nil {
			return nil, err
		}
	}
	id := "prompt_" + utils.RandomID()
	now := utils.NowMillis()
	_, err = s.manager.Global().Exec(
		`INSERT INTO saved_prompts (`+columns+`) VALUES (?, ?, ?, 1, ?, ?, ?)`,
		id, name, content, now, now, nullableString(projectID))
	if err != nil {
		if isUniqueErr(err) {
			return nil, ErrNameExists
		}
		return nil, err
	}
	return s.Get(id)
}

func (s *Service) Update(id string, in Update) (*Prompt, error) {
	var name, content, enabled any
	if in.Name != nil {
		cleaned, err := cleanName(*in.Name)
		if err != nil {
			return nil, err
		}
		name = cleaned
	}
	if in.Content != nil {
		cleaned, err := cleanContent(*in.Content)
		if err != nil {
			return nil, err
		}
		content = cleaned
	}
	if in.Enabled != nil {
		enabled = boolToInt(*in.Enabled)
	}
	var projectSet int
	var projectID any
	if in.ProjectID != nil {
		projectSet = 1
		cleaned := strings.TrimSpace(*in.ProjectID)
		if cleaned != "" {
			if err := s.checkProject(cleaned); err != nil {
				return nil, err
			}
		}
		projectID = nullableString(cleaned)
	}

	updated, err := scanPrompt(s.manager.Global().QueryRow(
		`UPDATE saved_prompts
		 SET name = CASE WHEN ? IS NULL THEN name ELSE ? END,
		     content = CASE WHEN ? IS NULL THEN content ELSE ? END,
		     enabled = CASE WHEN ? IS NULL THEN enabled ELSE ? END,
		     updated_at = ?,
		     project_id = CASE WHEN ? = 0 THEN project_id ELSE ? END
		 WHERE id = ?
		 RETURNING `+columns,
		name, name, content, content, enabled, enabled, utils.NowMillis(),
		projectSet, projectID, id))
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			return nil, ErrNotFound
		}
		if isUniqueErr(err) {
			return nil, ErrNameExists
		}
		return nil, err
	}
	return updated, nil
}

func (s *Service) Delete(id string) (bool, error) {
	res, err := s.manager.Global().Exec(`DELETE FROM saved_prompts WHERE id = ?`, id)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	return n > 0, nil
}

func boolToInt(v bool) int {
	if v {
		return 1
	}
	return 0
}

func nullableString(v string) any {
	if v == "" {
		return nil
	}
	return v
}

func isUniqueErr(err error) bool {
	return err != nil && strings.Contains(err.Error(), "UNIQUE constraint failed")
}
