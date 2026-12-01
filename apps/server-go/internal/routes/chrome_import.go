// Chrome import routes: expose the local Chrome data pass-through.
package routes

import (
	"errors"
	"log/slog"
	"strings"

	"github.com/gofiber/fiber/v2"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browser"
	chromeimport "github.com/Adelodunpeter25/console/apps/server-go/internal/services/chrome_import"
)

// registerChromeImportRoutes wires the two import endpoints. Both are
// registered after the device-token middleware, like the session routes:
// no public surface here.
func registerChromeImportRoutes(app *fiber.App, browserMgr *browser.Manager) {
	// GET /api/chrome/profiles — the profiles with data on this machine.
	app.Get("/api/chrome/profiles", func(c *fiber.Ctx) error {
		profiles := chromeimport.DetectProfiles()
		return c.JSON(fiber.Map{"success": true, "data": profiles})
	})

	// POST /api/chrome/import — {profileId, wantHistory, wantCookies}.
	app.Post("/api/chrome/import", func(c *fiber.Ctx) error {
		var body struct {
			ProfileID   string `json:"profileId"`
			WantHistory bool   `json:"wantHistory"`
			WantCookies bool   `json:"wantCookies"`
		}
		if err := c.BodyParser(&body); err != nil {
			return chromeImportError(c, fiber.StatusBadRequest, "invalid request body")
		}
		if body.ProfileID == "" {
			return chromeImportError(c, fiber.StatusBadRequest, "profileId is required")
		}

		resp := fiber.Map{"history": []chromeimport.ChromeHistoryEntry{}, "cookies": []chromeimport.ChromeCookie{}}
		if body.WantHistory {
			history, err := chromeimport.ReadHistory(body.ProfileID, 1000)
			if err != nil {
				return chromeImportError(c, fiber.StatusInternalServerError, err.Error())
			}
			resp["history"] = history
		}
		if body.WantCookies {
			cookies, err := chromeimport.ReadCookies(body.ProfileID)
			if err != nil {
				return chromeImportStatusCode(c, err)
			}
			resp["cookies"] = cookies
			if browserMgr != nil && len(cookies) > 0 {
				converted := make([]browser.Cookie, 0, len(cookies))
				for _, ck := range cookies {
					converted = append(converted, browser.Cookie{
						Domain:      ck.Domain,
						Path:        ck.Path,
						Name:        ck.Name,
						Value:       ck.Value,
						ExpiresAtMs: ck.ExpiresAtMs,
						Secure:      ck.Secure,
						HTTPOnly:    ck.HTTPOnly,
					})
				}
				if err := browserMgr.SetCookies(c.Context(), converted); err != nil {
					slog.Warn("failed to inject imported Chrome cookies into server browser", "error", err)
				}
			}
		}
		return c.JSON(fiber.Map{"success": true, "data": resp})
	})

	// POST /api/browser/cookies — inject cookies from a connected client into
	// the server's persistent headless Chromium profile.
	app.Post("/api/browser/cookies", func(c *fiber.Ctx) error {
		if browserMgr == nil {
			return chromeImportError(c, fiber.StatusServiceUnavailable, "server browser is unavailable")
		}
		var body struct {
			Cookies []browser.Cookie `json:"cookies"`
		}
		if err := c.BodyParser(&body); err != nil {
			return chromeImportError(c, fiber.StatusBadRequest, "invalid request body")
		}
		if err := browserMgr.SetCookies(c.Context(), body.Cookies); err != nil {
			return chromeImportError(c, fiber.StatusInternalServerError, err.Error())
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"synced": len(body.Cookies)}})
	})
}

// chromeImportStatusCode maps keychain failures to their real status: the
// secret could not be read, so the request is refused, not failed mid-way.
func chromeImportStatusCode(c *fiber.Ctx, err error) error {
	if strings.Contains(err.Error(), chromeimport.ErrNoKeychain.Error()) || errors.Is(err, chromeimport.ErrNoKeychain) {
		return chromeImportError(c, fiber.StatusConflict, err.Error())
	}
	return chromeImportError(c, fiber.StatusInternalServerError, err.Error())
}

func chromeImportError(c *fiber.Ctx, status int, message string) error {
	return c.Status(status).JSON(fiber.Map{"success": false, "error": message})
}
