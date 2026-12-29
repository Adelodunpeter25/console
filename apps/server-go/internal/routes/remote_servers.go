package routes

import (
	"errors"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
)

// RegisterRemoteServerRoutes lets the apps choose which of the account's other
// servers may work on this one, and see what they are doing. The routes do not
// exist while the feature flag is off.
func RegisterRemoteServerRoutes(app *fiber.App, svc *remote.Service, account *cloudauth.Service) {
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
	app.Get("/api/remote-servers", send)
	app.Put("/api/remote-servers", func(c fiber.Ctx) error {
		var change remote.Change
		if err := c.Bind().Body(&change); err != nil {
			return fail(c, fiber.StatusBadRequest, errors.New("request body must be valid JSON"))
		}
		if _, err := svc.Apply(change); err != nil {
			return fail(c, fiber.StatusInternalServerError, err)
		}
		if change.Allow != nil && account != nil {
			// Tell the other servers now, not at the next check-in.
			account.Refresh()
		}
		return send(c)
	})
}
