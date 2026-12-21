// Binary integration status (/api/integrations). The list is read-only; the
// per-integration install routes run the official setup for the server's
// platform when the user taps Install.
package routes

import (
	"errors"
	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/integrations"

	"github.com/gofiber/fiber/v3"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

// RegisterIntegrationRoutes wires the /api/integrations routes onto an app.
// Exported so route tests can build a Fiber app with only these routes,
// mirroring RegisterAuthRoutes.
func RegisterIntegrationRoutes(app *fiber.App) {
	app.Get("/api/integrations", func(c fiber.Ctx) error {
		raw, err := marshalIntegrations()
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// Install the managed gh CLI into the storage bin dir. Shown only when
	// no `gh` resolves; the call itself re-checks and no-ops to current
	// status when one does. Answers the full list so clients just replace
	// state. Failures are 502 with the reason verbatim (unreachable
	// github.com, checksum mismatch) or 400 for an unsupported platform —
	// never silent, since a quiet button is worse than none.
	app.Post("/api/integrations/gh/install", func(c fiber.Ctx) error {
		return installIntegration(c, "gh")
	})

	// Install the Linux desktop stack (Xvfb + XFCE) the Computer tab
	// streams. Same response shape and error mapping as the gh route.
	app.Post("/api/integrations/agent-browser/install", func(c fiber.Ctx) error {
		return installIntegration(c, "agent-browser")
	})

	app.Post("/api/integrations/desktop/install", func(c fiber.Ctx) error {
		return installIntegration(c, "desktop")
	})

	// Update an outdated gh / Agent Browser to the latest release. Only
	// offered when the row reports update_available; the handlers re-check
	// and no-op to current status when already current.
	app.Post("/api/integrations/gh/update", func(c fiber.Ctx) error {
		return updateIntegration(c, "gh")
	})

	app.Post("/api/integrations/agent-browser/update", func(c fiber.Ctx) error {
		return updateIntegration(c, "agent-browser")
	})

	// Install Firefox so the desktop's Web Browser menu opens a graphical
	// browser instead of the terminal fallback.
	app.Post("/api/integrations/browser/install", func(c fiber.Ctx) error {
		return installIntegration(c, "browser")
	})
}

// installIntegration dispatches one install request and answers the full row
// list, so clients replace state instead of patching a single row.
func installIntegration(c fiber.Ctx, id string) error {
	var err error
	switch id {
	case "gh":
		_, err = integrations.InstallGhCLI(c.Context())
	case "agent-browser":
		_, err = integrations.InstallAgentBrowser(c.Context())
	case "desktop":
		_, err = integrations.InstallDesktop(c.Context())
	case "browser":
		_, err = integrations.InstallBrowser(c.Context())
	default:
		return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "unknown integration"})
	}
	if err != nil {
		status := fiber.StatusBadGateway
		if errors.Is(err, integrations.ErrGhPlatformUnsupported) ||
			errors.Is(err, integrations.ErrAgentBrowserPlatformUnsupported) ||
			errors.Is(err, integrations.ErrDesktopPlatformUnsupported) ||
			errors.Is(err, integrations.ErrBrowserPlatformUnsupported) {
			status = fiber.StatusBadRequest
		}
		return c.Status(status).JSON(fiber.Map{"success": false, "error": err.Error()})
	}
	raw, err := marshalIntegrations()
	if err != nil {
		return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
	}
	return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
}

// updateIntegration mirrors installIntegration for the update action.
func updateIntegration(c fiber.Ctx, id string) error {
	var err error
	switch id {
	case "gh":
		_, err = integrations.UpdateGhCLI(c.Context())
	case "agent-browser":
		_, err = integrations.UpdateAgentBrowser(c.Context())
	default:
		return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "unknown integration"})
	}
	if err != nil {
		status := fiber.StatusBadGateway
		if errors.Is(err, integrations.ErrGhPlatformUnsupported) ||
			errors.Is(err, integrations.ErrAgentBrowserPlatformUnsupported) {
			status = fiber.StatusBadRequest
		}
		return c.Status(status).JSON(fiber.Map{"success": false, "error": err.Error()})
	}
	raw, err := marshalIntegrations()
	if err != nil {
		return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
	}
	return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
}

func marshalIntegrations() (json.RawMessage, error) {
	found := integrations.ListIntegrations()
	items := make([]*consolev1.IntegrationStatus, 0, len(found))
	for _, info := range found {
		items = append(items, integrationToProto(info))
	}
	return protoMarshal.Marshal(&consolev1.IntegrationsResponse{Integrations: items})
}

// integrationToProto converts the detector's plain shape to the wire type.
// Version and path stay absent (not empty) when the probe could not supply
// them, so clients read "unknown" rather than "".
func integrationToProto(info integrations.IntegrationInfo) *consolev1.IntegrationStatus {
	// Local copy: the installed flag has explicit presence, and taking the
	// address of a range variable would alias every row to the last one.
	installed := info.Installed
	out := &consolev1.IntegrationStatus{
		Id:          info.ID,
		Name:        info.Name,
		Description: info.Description,
		Installed:   &installed,
		InstallUrl:  info.InstallURL,
		InstallHint: info.InstallHint,
	}
	if info.Version != "" {
		out.Version = &info.Version
	}
	if info.Path != "" {
		out.BinaryPath = &info.Path
	}
	if info.LatestVersion != "" {
		out.LatestVersion = &info.LatestVersion
		out.UpdateAvailable = &info.UpdateAvailable
	}
	return out
}
