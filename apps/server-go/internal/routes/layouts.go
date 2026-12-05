package routes

import (
	"errors"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/layout"
	"github.com/gofiber/fiber/v2"
)

type putLayoutRequest struct {
	Version    int    `json:"version"`
	LayoutJSON string `json:"layoutJson"`
}

func RegisterLayoutRoutes(app *fiber.App, layouts *layout.Service) {
	app.Get("/api/sessions/:id/layout", func(c *fiber.Ctx) error {
		item, err := layouts.Get(c.Params("id"))
		if err != nil {
			return fail400(c, err)
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"layout": item}})
	})

	app.Put("/api/sessions/:id/layout", func(c *fiber.Ctx) error {
		var body putLayoutRequest
		if err := c.BodyParser(&body); err != nil {
			return fail400(c, err)
		}
		origin, _ := DeviceIDFromContext(c)
		item, err := layouts.WithOrigin(origin).Put(c.Params("id"), body.Version, body.LayoutJSON)
		if err != nil {
			if errors.Is(err, layout.ErrStaleLayout) {
				return c.Status(fiber.StatusConflict).JSON(fiber.Map{
					"success": false,
					"error":   "Layout version is stale. Reload the layout and retry.",
				})
			}
			return fail400(c, err)
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"layout": item}})
	})
}
