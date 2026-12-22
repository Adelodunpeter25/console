package routes

import "github.com/gofiber/fiber/v3"

// RegisterUpdateRoutes lets a signed-in client check this server's build and
// ask it to update now.
func RegisterUpdateRoutes[T any](app *fiber.App, status, update func() T) {
	app.Get("/api/update", func(c fiber.Ctx) error { return c.JSON(status()) })
	app.Post("/api/update", func(c fiber.Ctx) error { return c.JSON(update()) })
}
