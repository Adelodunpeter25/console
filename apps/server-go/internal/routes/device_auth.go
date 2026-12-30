package routes

import (
	"errors"
	"github.com/MoeForge/moego/json"
	"strings"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/auth"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

type authManager interface {
	Authenticate(string) (auth.Claims, error)
	AuthenticateStream(string) (auth.Claims, error)
	Pair(string, string, string) (auth.PairedDevice, error)
	ServerInfo() auth.ServerIdentity
}

func bearer(c fiber.Ctx) string {
	scheme, value, ok := strings.Cut(strings.TrimSpace(c.Get("Authorization")), " ")
	if !ok || !strings.EqualFold(scheme, "bearer") {
		return ""
	}
	return strings.TrimSpace(value)
}

// deviceStreamPath reports whether path is `/api/devices/<id>/stream`, the
// websocket a player page opens on the device's behalf.
func deviceStreamPath(path string) bool {
	return (strings.HasPrefix(path, "/api/devices/") && strings.HasSuffix(path, "/stream")) ||
		path == "/api/computer/ws" ||
		(strings.HasPrefix(path, "/api/sessions/") && strings.HasSuffix(path, "/browser/ws")) ||
		(strings.HasPrefix(path, "/api/sandbox-bridge/") &&
			(strings.HasSuffix(path, "/api/computer/ws") || strings.HasSuffix(path, "/browser/ws") || strings.HasSuffix(path, "/stream")))
}

func bridgePlayerPath(path string) bool {
	return strings.HasPrefix(path, "/api/sandbox-bridge/") &&
		(strings.HasSuffix(path, "/api/computer/player") || strings.HasSuffix(path, "/browser/player"))
}

func browserPlayerPath(path string) bool {
	return strings.HasPrefix(path, "/api/sessions/") && strings.HasSuffix(path, "/browser/player")
}

// mediaFilePath reports whether path is the media endpoint, the one ordinary
// HTTP route where a query-string token is accepted (media players and
// embedded webviews cannot always send an Authorization header).
func mediaFilePath(c fiber.Ctx) bool {
	return c.Method() == fiber.MethodGet && (c.Path() == "/api/fs/file/media" || c.Path() == "/api/fs/file/pdf-page" || c.Path() == "/api/fs/file/html")
}

// isWebSocketUpgrade mirrors the handshake test the upgrader performs. Browser
// scripting cannot set an Authorization header on a WebSocket handshake.
func isWebSocketUpgrade(c fiber.Ctx) bool {
	return strings.EqualFold(c.Get("Upgrade"), "websocket") &&
		strings.Contains(strings.ToLower(c.Get("Connection")), "upgrade")
}

func RequireDeviceToken(manager authManager) fiber.Handler {
	return func(c fiber.Ctx) error {
		// The player page is inert HTML with no data or secrets, and a webview
		// navigation cannot carry an Authorization header.
		if c.Method() == fiber.MethodGet && (c.Path() == "/api/devices/player" || c.Path() == "/api/computer/player" || browserPlayerPath(c.Path()) || bridgePlayerPath(c.Path())) {
			return c.Next()
		}
		if c.Method() == fiber.MethodGet && c.Path() == htmlPreviewPath && c.Query("ticket") != "" {
			if !redeemHTMLTicket(c.Query("ticket"), c.Query("path")) {
				return c.Status(fiber.StatusUnauthorized).JSON(fiber.Map{"success": false, "error": "Preview link expired. Reopen the preview."})
			}
			return c.Next()
		}
		credential := bearer(c)
		// A player page opening the stream websocket cannot send the header
		// either, so the device stream accepts its credential in the query
		// string. The media endpoint serves video/audio/PDF bytes to players
		// that likewise cannot set headers on some platforms, so it gets the
		// same GET-only fallback.
		// Ordinary HTTP stays header-only, keeping tokens out of access logs.
		if credential == "" &&
			(isWebSocketUpgrade(c) && deviceStreamPath(c.Path()) || mediaFilePath(c)) {
			credential = strings.TrimSpace(c.Query("token"))
		}
		claims, err := manager.Authenticate(credential)
		if err != nil {
			if errors.Is(err, auth.ErrStorageUnavailable) {
				return c.Status(fiber.StatusServiceUnavailable).JSON(fiber.Map{"success": false, "error": "Authentication store unavailable."})
			}
			return c.Status(fiber.StatusUnauthorized).JSON(fiber.Map{"success": false, "error": "Authentication required."})
		}
		c.Locals("authenticatedDeviceID", claims.Device)
		// Scripts in a previewed page can read their own URL, so swap the
		// long-lived token for a single-use ticket before the page loads.
		if c.Path() == htmlPreviewPath && c.Query("token") != "" {
			return c.Redirect().Status(fiber.StatusFound).To(htmlTicketURL(c))
		}
		return c.Next()
	}
}

// RegisterPairingRoutes wires the public pairing exchange. The grant is the
// only thing that authorizes a device, and it is consumed on use.
func RegisterPairingRoutes(app *fiber.App, manager authManager) {
	h := app.Group("/api/auth")

	h.Post("/pair", func(c fiber.Ctx) error {
		var req consolev1.PairDeviceRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &req); err != nil {
			return c.Status(400).JSON(fiber.Map{"success": false, "error": "Invalid request body."})
		}
		device, err := manager.Pair(req.GetGrant(), req.GetDeviceName(), req.GetPlatform())
		if err != nil {
			return c.Status(401).JSON(fiber.Map{"success": false, "error": "Pairing grant is invalid or expired."})
		}
		raw, err := protoMarshal.Marshal(&consolev1.PairDeviceResponse{
			Device: &consolev1.PairedDevice{
				Id:       device.ID,
				Name:     device.Name,
				Platform: device.Platform,
			},
			Token:     device.Token,
			ExpiresAt: device.ExpiresAt,
			Server:    serverIdentityProto(manager.ServerInfo()),
		})
		if err != nil {
			return c.Status(500).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})
}

// serverIdentityProto converts the server's identity for the wire.
//
// The base URL is omitted when empty: protojson drops an implicit empty
// string anyway, and a client that sees no base_url knows the server did
// not claim one rather than being handed a blank.
func serverIdentityProto(info auth.ServerIdentity) *consolev1.ServerIdentity {
	return &consolev1.ServerIdentity{
		Id:      info.ID,
		Name:    info.Name,
		Version: info.Version,
		BaseUrl: info.BaseURL,
	}
}
