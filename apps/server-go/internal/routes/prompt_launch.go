// Prompt launch route (POST /api/sessions/with-prompt).
//
// Creates a chat and starts its first run in one request, so a client that
// closes or loses its connection right after Send cannot leave an empty chat
// with the message unsent. The body is POST /api/sessions plus a `prompt`
// object shaped like the run body; the reply is the new session's header, and
// clients attach to the run through GET /api/sessions/:id/run/stream.
package routes

import (
	"log/slog"
	"strings"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func RegisterPromptLaunchRoutes(app *fiber.App, sessions *services.SessionService, runs *run.Service) {
	app.Post("/api/sessions/with-prompt", func(c fiber.Ctx) error {
		var req types.CreateSessionOptions
		var first struct {
			Prompt runPromptBody `json:"prompt"`
		}
		if json.Unmarshal(c.Body(), &req) != nil || json.Unmarshal(c.Body(), &first) != nil {
			return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
		}
		if strings.TrimSpace(first.Prompt.Prompt) == "" {
			return sessionError(c, fiber.StatusBadRequest, "Field 'prompt.prompt' is required.")
		}
		if req.Box || req.Worktree != nil {
			return sessionError(c, fiber.StatusBadRequest, "Use with-box or with-worktree for this chat.")
		}
		req.ProjectNull = bodyFieldIsNull(c.Body(), "projectId")

		header, err := sessions.WithOrigin(deviceOrigin(c)).Create(req)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		prompt, err := bodyToPrompt(header.ID, first.Prompt)
		if err == nil {
			_, err = runs.StartRun(header.ID, prompt)
		}
		if err != nil {
			// The client still holds the message and will offer it again, so
			// the empty chat goes rather than piling up on every retry.
			if _, delErr := sessions.SoftDelete(header.ID); delErr != nil {
				slog.Warn("prompt launch: could not remove the empty chat", "session", header.ID, "error", delErr)
			} else if _, delErr := sessions.PermanentDelete(header.ID); delErr != nil {
				slog.Warn("prompt launch: could not remove the empty chat", "session", header.ID, "error", delErr)
			}
			return sessionError(c, fiber.StatusBadRequest, err.Error())
		}

		if fresh, err := sessions.Header(header.ID); err == nil && fresh != nil {
			header = *fresh
		}
		raw, err := protoMarshal.Marshal(sessionHeaderToProto(header, runs.IsActive(header.ID)))
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})
}
