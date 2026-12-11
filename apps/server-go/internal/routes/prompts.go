// Reusable prompt routes (/api/prompts). Prompts are global to the server;
// clients show enabled ones as chips and send their content when picked.
package routes

import (
	"errors"
	"strings"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v2"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	promptsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/prompt"
)

func promptToProto(p promptsvc.Prompt) *consolev1.Prompt {
	return &consolev1.Prompt{
		Id: p.ID, Name: p.Name, Content: p.Content, Enabled: p.Enabled,
		CreatedAt: p.CreatedAt, UpdatedAt: p.UpdatedAt, ProjectId: p.ProjectID,
	}
}

func sendPromptList(c *fiber.Ctx, list []promptsvc.Prompt) error {
	items := make([]*consolev1.Prompt, 0, len(list))
	for _, p := range list {
		items = append(items, promptToProto(p))
	}
	data, err := marshalProtoList(items)
	if err != nil {
		return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
	}
	return c.JSON(fiber.Map{"success": true, "data": data})
}

func sendPrompt(c *fiber.Ctx, p *promptsvc.Prompt) error {
	raw, err := protoMarshal.Marshal(promptToProto(*p))
	if err != nil {
		return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
	}
	return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
}

// publishPrompt sends the canonically encoded prompt in the event payload.
// Clients apply that payload locally instead of refetching the whole list.
func publishPrompt(origin, op string, p promptsvc.Prompt) {
	raw, err := protoMarshal.Marshal(promptToProto(p))
	if err != nil {
		return
	}
	events.PublishFrom(origin, events.EntityPrompt, p.ID, op, string(raw))
}

func promptError(c *fiber.Ctx, err error) error {
	if errors.Is(err, promptsvc.ErrNotFound) || errors.Is(err, promptsvc.ErrProjectMissing) {
		return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": err.Error()})
	}
	return fail400(c, err)
}

func RegisterPromptRoutes(app *fiber.App, prompts *promptsvc.Service) {
	app.Get("/api/prompts", func(c *fiber.Ctx) error {
		projectID := strings.TrimSpace(c.Query("projectId"))
		if projectID == "" {
			projectID = strings.TrimSpace(c.Query("project_id"))
		}
		list, err := prompts.List(projectID)
		if err != nil {
			return promptError(c, err)
		}
		return sendPromptList(c, list)
	})

	app.Post("/api/prompts", func(c *fiber.Ctx) error {
		var body consolev1.CreatePromptRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &body); err != nil {
			return fail400(c, errors.New("Invalid body."))
		}
		created, err := prompts.Create(body.Name, body.Content, body.GetProjectId())
		if err != nil {
			return promptError(c, err)
		}
		publishPrompt(deviceOrigin(c), events.OpCreated, *created)
		return sendPrompt(c, created)
	})

	app.Patch("/api/prompts/:id", func(c *fiber.Ctx) error {
		var body consolev1.UpdatePromptRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &body); err != nil {
			return fail400(c, errors.New("Invalid body."))
		}
		updated, err := prompts.Update(c.Params("id"), promptsvc.Update{
			Name: body.Name, Content: body.Content, Enabled: body.Enabled,
			ProjectID: body.ProjectId,
		})
		if err != nil {
			return promptError(c, err)
		}
		publishPrompt(deviceOrigin(c), events.OpUpdated, *updated)
		return sendPrompt(c, updated)
	})

	app.Delete("/api/prompts/:id", func(c *fiber.Ctx) error {
		deleted, err := prompts.Delete(c.Params("id"))
		if err != nil {
			return promptError(c, err)
		}
		if !deleted {
			return promptError(c, promptsvc.ErrNotFound)
		}
		raw, err := protoMarshal.Marshal(&consolev1.DeletePromptResponse{Id: c.Params("id"), Deleted: true})
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		events.PublishFrom(deviceOrigin(c), events.EntityPrompt, c.Params("id"), events.OpDeleted, "")
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})
}
