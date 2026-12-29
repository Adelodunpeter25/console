package routes

import (
	"errors"
	"strings"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
)

// moveError answers with a refusal that has to do with moving chats, and
// reports false for any other error.
func moveError(c fiber.Ctx, err error) (handled bool, reply error) {
	var refused *remote.MoveError
	if !errors.As(err, &refused) {
		return false, nil
	}
	body := fiber.Map{"success": false, "error": refused.Reason, "code": refused.Code}
	if refused.Size > 0 {
		body["size"] = refused.Size
	}
	if refused.To != nil {
		body["moved"] = refused.To
	}
	status := fiber.StatusConflict
	if refused.Code == "not_found" || refused.Code == "server_unknown" {
		status = fiber.StatusNotFound
	}
	return true, c.Status(status).JSON(body)
}

// chatLocked is moveError for requests about the chat itself, whose codes say
// that it is the chat that moved.
func chatLocked(c fiber.Ctx, err error) (handled bool, reply error) {
	var refused *remote.MoveError
	if !errors.As(err, &refused) {
		return false, nil
	}
	copied := *refused
	copied.Code = "chat_" + refused.Code
	return moveError(c, &copied)
}

// RegisterMoveRoutes lets the apps move a chat to another of the account's
// servers. They are there while the feature is off too, since a chat that moved
// before stays where it went.
func RegisterMoveRoutes(app *fiber.App, svc *remote.Service) {
	if svc == nil {
		return
	}
	fail := func(c fiber.Ctx, err error) error {
		if handled, reply := moveError(c, err); handled {
			return reply
		}
		return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error(), "code": "failed"})
	}
	ok := func(c fiber.Ctx, status int, data any) error {
		return c.Status(status).JSON(fiber.Map{"success": true, "data": data})
	}
	app.Get("/api/sessions/moved", func(c fiber.Ctx) error {
		list, err := svc.MovedChats()
		if err != nil {
			return fail(c, err)
		}
		return ok(c, fiber.StatusOK, list)
	})
	app.Get("/api/sessions/:id/move", func(c fiber.Ctx) error {
		status, err := svc.MoveStatus(c.Context(), c.Params("id"))
		if err != nil {
			return fail(c, err)
		}
		return ok(c, fiber.StatusOK, status)
	})
	app.Get("/api/sessions/:id/move/options", func(c fiber.Ctx) error {
		options, err := svc.MoveOptions(c.Context(), c.Params("id"), c.Query("serverId"))
		if err != nil {
			return fail(c, err)
		}
		return ok(c, fiber.StatusOK, options)
	})
	app.Post("/api/sessions/:id/move", func(c fiber.Ctx) error {
		var req remote.MoveRequest
		if err := c.Bind().Body(&req); err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Invalid request body.", "code": "failed"})
		}
		// The id outlives this request.
		move, err := svc.StartMove(c.Context(), strings.Clone(c.Params("id")), req)
		if err != nil {
			return fail(c, err)
		}
		return ok(c, fiber.StatusAccepted, move)
	})
	app.Delete("/api/sessions/:id/move", func(c fiber.Ctx) error {
		move, err := svc.CancelMove(c.Params("id"))
		if err != nil {
			return fail(c, err)
		}
		return ok(c, fiber.StatusOK, move)
	})
	app.Post("/api/sessions/:id/move/unlock", func(c fiber.Ctx) error {
		var req struct {
			Force bool `json:"force"`
		}
		if len(c.Body()) > 0 {
			if err := c.Bind().Body(&req); err != nil {
				return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Invalid request body.", "code": "failed"})
			}
		}
		if err := svc.Unlock(strings.Clone(c.Params("id")), req.Force); err != nil {
			return fail(c, err)
		}
		return ok(c, fiber.StatusOK, nil)
	})
}
