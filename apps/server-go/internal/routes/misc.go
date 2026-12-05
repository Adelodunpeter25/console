// Config + notifications routes.
package routes

import (
	"github.com/gofiber/fiber/v2"
)

var approvalModes = []fiber.Map{
	{"value": "plan-mode", "label": "Plan", "description": "Plan only, no execution"},
	{"value": "full-access", "label": "Full Access", "description": "Run everything without asking"},
}

func registerMiscRoutes(app *fiber.App) {
	app.Get("/api/config/approval-modes", func(c *fiber.Ctx) error {
		return c.JSON(fiber.Map{"success": true, "data": approvalModes})
	})

}
