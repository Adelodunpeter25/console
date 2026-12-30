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
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// pilotOnly makes a route behave as if it did not exist while the Pilot
// experiment is off.
func pilotOnly(handler fiber.Handler) fiber.Handler {
	return func(c fiber.Ctx) error {
		if !session.PilotEnabled() {
			return c.Next()
		}
		return handler(c)
	}
}

type pilotModel struct {
	Provider string `json:"provider"`
	ModelID  string `json:"modelId"`
}

// valid reports whether both parts are there, or neither.
func (m *pilotModel) valid() bool { return m == nil || (m.Provider == "") == (m.ModelID == "") }

// missingProject returns the first id that is no project here, or "".
func missingProject(projects *projectssvc.ProjectService, ids []string) string {
	for _, id := range ids {
		if _, err := projects.Get(id); err != nil {
			return id
		}
	}
	return ""
}

func sendPilot(c fiber.Ctx, sessions *services.SessionService, id string) error {
	header, err := sessions.Header(id)
	if err != nil {
		return sessionError(c, fiber.StatusInternalServerError, err.Error())
	}
	if header == nil || !header.Pilot {
		return sessionError(c, fiber.StatusNotFound, "Pilot not found.")
	}
	projects, err := sessions.PilotProjects(id)
	if err != nil {
		return sessionError(c, fiber.StatusInternalServerError, err.Error())
	}
	provider, modelID, err := sessions.SessionModel(id)
	if err != nil {
		return sessionError(c, fiber.StatusInternalServerError, err.Error())
	}
	var model *pilotModel
	if modelID != "" {
		model = &pilotModel{Provider: provider, ModelID: modelID}
	}
	list := make([]fiber.Map, 0, len(projects))
	for _, project := range projects {
		list = append(list, fiber.Map{"id": project.ID, "name": project.Name, "path": project.Path})
	}
	return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"sessionId": id, "projects": list, "sessionModel": model}})
}

func RegisterPilotRoutes(app *fiber.App, projects *projectssvc.ProjectService, sessions *services.SessionService, runs *run.Service) {
	// POST /api/projects/:id/pilot — open the project's first pilot chat, creating it
	// when there is none. Body {"new": true} always creates another, and takes what
	// it is set up with. The project is the pilot's own folder; projectIds are the
	// others it works in.
	app.Post("/api/projects/:id/pilot", pilotOnly(func(c fiber.Ctx) error {
		var body struct {
			New           bool        `json:"new"`
			Name          string      `json:"name"`
			Provider      string      `json:"provider"`
			ModelID       string      `json:"modelId"`
			ThinkingLevel string      `json:"thinkingLevel"`
			ProjectIDs    []string    `json:"projectIds"`
			SessionModel  *pilotModel `json:"sessionModel"`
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
		writer := sessions.WithOrigin(deviceOrigin(c))
		var header types.SessionHeader
		if body.New {
			if (body.Provider == "") != (body.ModelID == "") || !body.SessionModel.valid() {
				return sessionError(c, fiber.StatusBadRequest, "A model needs its provider.")
			}
			if missing := missingProject(projects, body.ProjectIDs); missing != "" {
				return sessionError(c, fiber.StatusBadRequest, "Project '"+missing+"' not found.")
			}
			opts := services.PilotOptions{
				Name: body.Name, Provider: body.Provider, ModelID: body.ModelID, Thinking: body.ThinkingLevel, ProjectIDs: body.ProjectIDs,
			}
			if body.SessionModel != nil {
				opts.SessionProvider, opts.SessionModelID = body.SessionModel.Provider, body.SessionModel.ModelID
			}
			header, err = writer.CreatePilot(project, opts)
		} else {
			header, err = writer.OpenPilot(project)
		}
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

	// GET /api/sessions/:id/pilot — a pilot's projects, its own first, and the model
	// of the sessions it starts, null when that is its own.
	app.Get("/api/sessions/:id/pilot", pilotOnly(func(c fiber.Ctx) error {
		return sendPilot(c, sessions, c.Params("id"))
	}))

	// PATCH /api/sessions/:id/pilot — change either. The pilot's own project stays
	// its first one, whether it is named or not. A sessionModel without a modelId
	// goes back to the pilot's own model.
	app.Patch("/api/sessions/:id/pilot", pilotOnly(func(c fiber.Ctx) error {
		var body struct {
			ProjectIDs   *[]string   `json:"projectIds"`
			SessionModel *pilotModel `json:"sessionModel"`
		}
		if err := json.Unmarshal(c.Body(), &body); err != nil {
			return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
		}
		id := c.Params("id")
		header, err := sessions.Header(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if header == nil || !header.Pilot || header.ProjectID == nil {
			return sessionError(c, fiber.StatusNotFound, "Pilot not found.")
		}
		if locked, reply := chatLocked(c, sessions.MoveLock(id)); locked {
			return reply
		}
		if !body.SessionModel.valid() {
			return sessionError(c, fiber.StatusBadRequest, "A model needs its provider.")
		}
		if body.ProjectIDs != nil {
			if missing := missingProject(projects, *body.ProjectIDs); missing != "" {
				return sessionError(c, fiber.StatusBadRequest, "Project '"+missing+"' not found.")
			}
		}
		writer := sessions.WithOrigin(deviceOrigin(c))
		if body.SessionModel != nil {
			if err := writer.SetSessionModel(id, body.SessionModel.Provider, body.SessionModel.ModelID); err != nil {
				return sessionError(c, fiber.StatusInternalServerError, err.Error())
			}
		}
		if body.ProjectIDs != nil {
			if err := writer.SetPilotProjects(id, append([]string{*header.ProjectID}, *body.ProjectIDs...)); err != nil {
				return sessionError(c, fiber.StatusInternalServerError, err.Error())
			}
		}
		return sendPilot(c, sessions, id)
	}))

	// GET /api/sessions/:id/children — the sessions below this one at every level,
	// oldest first, with where each stands. One on another server names it, and one
	// in another project is marked.
	app.Get("/api/sessions/:id/children", pilotOnly(func(c fiber.Ctx) error {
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
			item := sessionListItemToProto(child.SessionHeader, active)
			item.ParentSessionId = child.ParentSessionID
			raw, err := protoMarshal.Marshal(item)
			if err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			out = append(out, fiber.Map{
				"session": json.RawMessage(raw), "state": child.RunState(active), "lastReport": child.LastReport,
				"otherProject": child.OtherProject, "tokens": fiber.Map{"input": child.Input, "output": child.Output},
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
			out = append(out, fiber.Map{"session": json.RawMessage(raw), "server": child.Server, "state": child.State, "lastReport": child.LastReport, "offline": child.Offline})
		}
		return c.JSON(fiber.Map{"success": true, "data": out})
	}))

	// POST /api/sessions/:id/stop-all — stop this session and every session below
	// it. None of them starts again until someone writes there.
	app.Post("/api/sessions/:id/stop-all", pilotOnly(func(c fiber.Ctx) error {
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
