package routes

import (
	"database/sql"
	"errors"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
)

// conductorOnly makes a route behave as if it did not exist while the Conductor
// experiment is off.
func conductorOnly(handler fiber.Handler) fiber.Handler {
	return func(c fiber.Ctx) error {
		if !session.ConductorEnabled() {
			return c.Next()
		}
		return handler(c)
	}
}

func RegisterConductorRoutes(app *fiber.App, projects *projectssvc.ProjectService, sessions *services.SessionService, runs *run.Service) {
	// POST /api/projects/:id/conductor — open the project's first conductor chat,
	// creating it when there is none. Body {"new": true} always creates another.
	app.Post("/api/projects/:id/conductor", conductorOnly(func(c fiber.Ctx) error {
		var body struct {
			New bool `json:"new"`
		}
		if len(c.Body()) > 0 {
			if err := json.Unmarshal(c.Body(), &body); err != nil {
				return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
			}
		}
		project, err := projects.Get(c.Params("id"))
		if errors.Is(err, sql.ErrNoRows) {
			return sessionError(c, fiber.StatusNotFound, "Project not found.")
		}
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		header, err := sessions.WithOrigin(deviceOrigin(c)).OpenConductor(project, body.New)
		if errors.Is(err, session.ErrCwdMissing) {
			return sessionError(c, fiber.StatusBadRequest, err.Error())
		}
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		raw, err := protoMarshal.Marshal(sessionHeaderToProto(header, runs.IsActive(header.ID)))
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	}))
}
