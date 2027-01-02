// The in-sandbox half of the provider-neutral bridge. `console bridge` serves
// the exact existing Console terminal websocket protocol from inside a remote
// sandbox; installing it needs only install.sh, so the same binary and protocol
// work on boat, E2B, Daytona or a local container.
package bridge

import (
	"crypto/subtle"
	"errors"
	"fmt"
	"strings"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/routes"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browser"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/computer"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
)

func isPlayerPage(path string) bool {
	return path == "/api/computer/player" || strings.HasSuffix(path, "/browser/player")
}

// Serve starts the bridge on port, requiring token on every route except
// /health and inert player HTML. Terminal, computer stream and browser preview
// use the exact protocols and paths of the main Console server.
func Serve(port int, token string) error {
	if token == "" {
		return errors.New("bridge requires --token")
	}
	app := fiber.New()
	app.Use(func(c fiber.Ctx) error {
		if c.Path() == "/health" || (c.Method() == fiber.MethodGet && isPlayerPage(c.Path())) {
			return c.Next()
		}
		given := strings.TrimPrefix(c.Get("Authorization"), "Bearer ")
		if given == "" {
			given = c.Query("token")
		}
		if subtle.ConstantTimeCompare([]byte(given), []byte(token)) != 1 {
			return c.Status(fiber.StatusUnauthorized).JSON(fiber.Map{"error": "unauthorized"})
		}
		return c.Next()
	})
	app.Get("/health", func(c fiber.Ctx) error {
		return c.JSON(fiber.Map{"ok": true})
	})
	pty := terminal.NewPtyManager(nil, func(string) string { return "" })
	routes.RegisterTerminalRoutes(app, pty)
	routes.RegisterComputerRoutes(app, computer.Default())
	mgr := browser.NewManager()
	defer mgr.Close()
	routes.RegisterBrowserRoutes(app, mgr)
	// Exposes the same BrowserHandler the agent's browser tool uses, so a
	// remote session can open tabs and drive the live preview.
	app.Post("/api/sessions/:id/browser/action", func(c fiber.Ctx) error {
		var req tools.BrowserActionRequest
		if err := json.Unmarshal(c.Body(), &req); err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"error": "invalid browser action"})
		}
		res, err := mgr.HandlerFor(c.Params("id"))(c.Context(), req)
		if err != nil {
			return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		return c.JSON(fiber.Map{"success": true, "data": res})
	})
	return app.Listen(fmt.Sprintf(":%d", port))
}
