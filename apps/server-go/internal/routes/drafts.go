// Chat draft routes (/api/drafts/:sessionId): per-chat composer text,
// mentions and staged file comments, synced across devices. Clients pull on
// open and push on pause/blur; an applied write also publishes a draft event
// so other devices refetch it.
package routes

import (
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	draft "github.com/Adelodunpeter25/console/apps/server-go/internal/services/draft"
	"github.com/MoeForge/moego/json"
	"time"

	"github.com/gofiber/fiber/v3"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

func RegisterDraftRoutes(app *fiber.App, drafts *draft.Service) {
	app.Get("/api/drafts", func(c fiber.Ctx) error {
		ids, err := drafts.ListSessionIDs()
		if err != nil {
			return fail400(c, err)
		}
		raw, err := protoMarshal.Marshal(&consolev1.ListDraftsResponse{SessionIds: ids})
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// GET returns {draft: null} when the chat has none.
	app.Get("/api/drafts/:sessionId", func(c fiber.Ctx) error {
		draft, err := drafts.Get(c.Params("sessionId"))
		if err != nil {
			return fail400(c, err)
		}
		if draft == nil {
			return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"draft": nil}})
		}
		raw, err := protoMarshal.Marshal(draft)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"draft": json.RawMessage(raw)}})
	})

	app.Put("/api/drafts/:sessionId", func(c fiber.Ctx) error {
		var body consolev1.ChatDraft
		if err := protoUnmarshal.Unmarshal(c.Body(), &body); err != nil {
			return fail400(c, err)
		}
		body.SessionId = c.Params("sessionId")
		applied, draft, err := drafts.Put(&body)
		if err != nil {
			return fail400(c, err)
		}
		if applied {
			events.PublishFrom(deviceOrigin(c), events.EntityDraft, body.SessionId, events.OpUpdated, "")
		}
		raw, err := protoMarshal.Marshal(&consolev1.PutDraftResponse{Applied: applied, Draft: draft})
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	app.Delete("/api/drafts/:sessionId", func(c fiber.Ctx) error {
		if _, _, err := drafts.Put(&consolev1.ChatDraft{
			SessionId: c.Params("sessionId"),
			UpdatedAt: time.Now().UnixMilli(),
		}); err != nil {
			return fail400(c, err)
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{}})
	})
}
