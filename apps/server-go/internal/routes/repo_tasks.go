// Task-from-repo route (POST /api/sessions/from-repo).
//
// The one-tap path behind the mobile/desktop repo pickers: paste a GitHub
// URL, get a registered project and a session ready for a prompt — without
// the repo existing locally first. It composes the two bootstrap pieces the
// New-project dialog uses (ProjectBootstrapService.Clone + ProjectService.
// Create), reusing a project already registered at the target directory
// instead of cloning over it. The client sends its prompt to the normal
// POST /api/sessions/:id/run afterwards, which keeps run-start and SSE
// streaming in the request the UI already knows how to make.
package routes

import (
	"errors"
	"fmt"
	"github.com/MoeForge/moego/json"
	"path/filepath"
	"strings"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jobs"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

func RegisterRepoTaskRoutes(app *fiber.App, projects *projectssvc.ProjectService, bootstrap *projectssvc.ProjectBootstrapService, sessions *services.SessionService) {
	app.Post("/api/sessions/from-repo", func(c fiber.Ctx) error {
		var body struct {
			Url       string `json:"url"`
			Name      string `json:"name"`
			ParentDir string `json:"parentDir"`
		}
		if err := c.Bind().Body(&body); err != nil {
			return fail400(c, fmt.Errorf("Invalid body."))
		}
		url := strings.TrimSpace(body.Url)
		if url == "" {
			return fail400(c, fmt.Errorf("Field 'url' is required."))
		}
		name := strings.TrimSpace(body.Name)
		if name == "" {
			parsed, err := bootstrap.RepoName(url)
			if err != nil {
				return failProjectBootstrap(c, err)
			}
			name = parsed
		}

		// Where the clone would land — the same rule Clone applies. A
		// project already registered there is reused as-is: tapping the same
		// repo twice in the picker must not clone a second copy.
		parent := body.ParentDir
		if strings.TrimSpace(parent) == "" {
			parent = utils.ProjectsDir()
		}
		dir := filepath.Join(parent, name)
		origin, _ := DeviceIDFromContext(c)

		return runOrStart(c, "repo-task", dir, func(report jobs.Report) jobs.Outcome {
			project, err := projects.GetByDir(dir)
			if err != nil {
				cloneDir, err := bootstrap.Clone(url, body.ParentDir, name, cloneProgress(report))
				if err != nil {
					return bootstrapFailed(err)
				}
				project, err = projects.WithOrigin(origin).Create(projectssvc.CreateProjectOptions{Name: name, Dir: cloneDir})
				if err != nil {
					return jobFailed(fiber.StatusBadRequest, err)
				}
			}

			header, err := sessions.WithOrigin(origin).Create(types.CreateSessionOptions{
				Title:     project.Name,
				Cwd:       project.Path,
				ProjectID: &project.ID,
			})
			if err != nil {
				return jobFailed(fiber.StatusBadRequest, err)
			}

			projRaw, err := protoMarshal.Marshal(projectToProto(project))
			if err != nil {
				return jobFailed(fiber.StatusInternalServerError, errors.New("encode failed"))
			}
			// This route only creates a session with no prompt, so it has no run.
			sessRaw, err := protoMarshal.Marshal(sessionHeaderToProto(header, false))
			if err != nil {
				return jobFailed(fiber.StatusInternalServerError, errors.New("encode failed"))
			}
			return jobOK(fiber.Map{
				"project": json.RawMessage(projRaw),
				"session": json.RawMessage(sessRaw),
			})
		})
	})
}
