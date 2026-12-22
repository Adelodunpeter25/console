package routes

import (
	"errors"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/egress"
)

// RegisterEgressRoutes lets the apps choose whose internet connection the
// browsers use.
func RegisterEgressRoutes(app *fiber.App, svc *egress.Service, account *cloudauth.Service) {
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
	app.Get("/api/egress", send)
	app.Put("/api/egress", func(c fiber.Ctx) error {
		var change egress.Change
		if err := c.Bind().Body(&change); err != nil {
			return fail(c, fiber.StatusBadRequest, errors.New("request body must be valid JSON"))
		}
		if _, err := svc.Apply(c.Context(), change); err != nil {
			status := fiber.StatusInternalServerError
			if errors.Is(err, egress.ErrUnknownServer) {
				status = fiber.StatusBadRequest
			}
			return fail(c, status, err)
		}
		if change.Share != nil && account != nil {
			// Tell the other servers now, not at the next check-in.
			account.Refresh()
		}
		return send(c)
	})
	app.Post("/api/egress/test", func(c fiber.Ctx) error {
		ip, err := svc.PublicIP(c.Context())
		if err != nil {
			return fail(c, fiber.StatusBadGateway, err)
		}
		return c.JSON(fiber.Map{"ip": ip})
	})
	app.Post("/api/egress/panel-proxy", func(c fiber.Ctx) error {
		url, err := svc.PanelProxyURL()
		if err != nil {
			return fail(c, fiber.StatusInternalServerError, err)
		}
		return c.JSON(fiber.Map{"url": url})
	})
}
