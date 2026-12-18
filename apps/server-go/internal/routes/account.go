package routes

import (
	"context"
	"strings"
	"time"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
)

// RegisterAccountRoutes lets an already-paired client link this server to its
// Console account with a one-time code, with no terminal needed.
func RegisterAccountRoutes(app *fiber.App, svc *cloudauth.Service, name func() string, dir string) {
	if svc == nil {
		return
	}
	app.Get("/api/account/status", func(c fiber.Ctx) error {
		cred, revoked := svc.Status()
		if cred == nil {
			return c.JSON(fiber.Map{"enrolled": false})
		}
		return c.JSON(fiber.Map{"enrolled": true, "serverId": cred.ServerID, "account": cred.Account, "revoked": revoked})
	})
	app.Post("/api/account/enroll", func(c fiber.Ctx) error {
		var body struct {
			Code string `json:"code"`
		}
		if err := c.Bind().Body(&body); err != nil || strings.TrimSpace(body.Code) == "" {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "A code is required."})
		}
		if cred, _ := svc.Status(); cred != nil {
			return c.Status(fiber.StatusConflict).JSON(fiber.Map{"success": false, "error": "This server is already linked to an account."})
		}
		ctx, cancel := context.WithTimeout(c.Context(), 30*time.Second)
		defer cancel()
		_, err := cloudauth.EnrollWithCode(ctx, dir, cloudauth.ResolveAPI("", cloudauth.DefaultAPI), body.Code, cloudauth.DefaultMachine(name()))
		if err != nil {
			return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		svc.Refresh()
		return c.JSON(fiber.Map{"success": true})
	})
	app.Post("/api/account/disconnect", func(c fiber.Ctx) error {
		if err := cloudauth.ClearCredential(dir); err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		return c.JSON(fiber.Map{"success": true})
	})
}
