package routes

import (
	"errors"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
)

// RegisterRemoteServerRoutes lets the apps choose which of the account's other
// servers may work on this one, and see what they are doing. They answer as if
// they did not exist while the feature is off, which the apps go by.
// /api/features turns it on and off.
func RegisterRemoteServerRoutes(app *fiber.App, svc *remote.Service) {
	if svc == nil {
		return
	}
	fail := func(c fiber.Ctx, status int, err error) error {
		return c.Status(status).JSON(fiber.Map{"success": false, "error": err.Error()})
	}
	send := func(c fiber.Ctx) error {
		status, err := svc.Status(c.Context())
		if err != nil {
			return fail(c, fiber.StatusInternalServerError, err)
		}
		return c.JSON(status)
	}
	whenOn := func(handle fiber.Handler) fiber.Handler {
		return func(c fiber.Ctx) error {
			if !svc.On() {
				return c.Next()
			}
			return handle(c)
		}
	}
	features := func(c fiber.Ctx) error {
		return c.JSON(fiber.Map{remote.Feature: svc.On()})
	}
	app.Get("/api/features", features)
	app.Put("/api/features", func(c fiber.Ctx) error {
		var change map[string]bool
		if err := c.Bind().Body(&change); err != nil {
			return fail(c, fiber.StatusBadRequest, errors.New("request body must be a JSON object such as {\"remoteServers\": true}"))
		}
		on, ok := change[remote.Feature]
		if !ok || len(change) != 1 {
			return fail(c, fiber.StatusBadRequest, errors.New("the only feature that can be changed here is "+remote.Feature))
		}
		if err := svc.SetOn(on); err != nil {
			return fail(c, fiber.StatusInternalServerError, err)
		}
		return features(c)
	})
	app.Get("/api/remote-servers", whenOn(send))
	app.Put("/api/remote-servers", whenOn(func(c fiber.Ctx) error {
		var change remote.Change
		if err := c.Bind().Body(&change); err != nil {
			return fail(c, fiber.StatusBadRequest, errors.New("request body must be valid JSON"))
		}
		if _, err := svc.Apply(change); err != nil {
			return fail(c, fiber.StatusInternalServerError, err)
		}
		return send(c)
	}))
}
