package routes

import (
	"database/sql"
	"errors"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v3"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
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

	// GET /api/sessions/:id/children — the sessions below this one at every level,
	// oldest first, with where each stands. One on another server names it.
	app.Get("/api/sessions/:id/children", conductorOnly(func(c fiber.Ctx) error {
		id := c.Params("id")
		if !runs.SessionExists(id) {
			return sessionError(c, fiber.StatusNotFound, "Session not found.")
		}
		children, err := sessions.Children(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		out := make([]fiber.Map, 0, len(children))
		starters := []string{id}
		for _, child := range children {
			starters = append(starters, child.ID)
			active := runs.IsActive(child.ID)
			raw, err := protoMarshal.Marshal(sessionListItemToProto(child.SessionHeader, active))
			if err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			out = append(out, fiber.Map{
				"session": json.RawMessage(raw), "state": child.RunState(active), "lastReport": child.LastReport,
				"tokens": fiber.Map{"input": child.Input, "output": child.Output},
			})
		}
		for _, child := range runs.AwaySessions(starters...) {
			item := &consolev1.SessionListItem{Id: child.ID, Title: child.Title, ParentSessionId: &child.Chat}
			if child.Branch != "" {
				item.Worktree = &consolev1.SessionWorktree{Branch: child.Branch}
			}
			raw, err := protoMarshal.Marshal(item)
			if err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			out = append(out, fiber.Map{"session": json.RawMessage(raw), "server": child.Server, "state": child.State, "lastReport": child.LastReport})
		}
		return c.JSON(fiber.Map{"success": true, "data": out})
	}))

	// POST /api/sessions/:id/stop-all — stop this session and every session below
	// it. None of them starts again until someone writes there.
	app.Post("/api/sessions/:id/stop-all", conductorOnly(func(c fiber.Ctx) error {
		id := c.Params("id")
		stopped, err := runs.StopAll(id)
		if errors.Is(err, run.ErrNoSession) {
			return sessionError(c, fiber.StatusNotFound, "Session not found.")
		}
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"sessionId": id, "stopped": stopped}})
	}))
}
