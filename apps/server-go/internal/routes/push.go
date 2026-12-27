package routes

import "github.com/gofiber/fiber/v3"

type pushService interface {
	Register(deviceID, publicKey string) error
	Present()
}

// RegisterPushRoutes lets a phone ask for notifications and a desktop say it is in use.
func RegisterPushRoutes(app *fiber.App, push pushService) {
	app.Post("/api/push/register", func(c fiber.Ctx) error {
		var body struct {
			DeviceID  string `json:"device_id"`
			PublicKey string `json:"public_key"`
		}
		if err := c.Bind().Body(&body); err != nil {
			return c.SendStatus(fiber.StatusBadRequest)
		}
		if err := push.Register(body.DeviceID, body.PublicKey); err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"error": err.Error()})
		}
		return c.SendStatus(fiber.StatusNoContent)
	})
	app.Post("/api/push/presence", func(c fiber.Ctx) error {
		push.Present()
		return c.SendStatus(fiber.StatusNoContent)
	})
}
