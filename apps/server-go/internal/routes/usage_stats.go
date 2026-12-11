// Token usage stats route (/api/usage/stats?days=7|30|90).
package routes

import (
	"errors"

	"github.com/gofiber/fiber/v2"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/usagestats"
)

func RegisterUsageStatsRoutes(app *fiber.App, svc *usagestats.Service) {
	app.Get("/api/usage/stats", func(c *fiber.Ctx) error {
		days := c.QueryInt("days", 30)
		if days < 1 || days > 365 {
			return fail400(c, errors.New("days must be between 1 and 365"))
		}
		sum, err := svc.Summary(days)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		return c.JSON(fiber.Map{"success": true, "data": sum})
	})
}
