// Prompt launch route (POST /api/sessions/with-prompt).
//
// Creates a chat and starts its first run in one request, so a client that
// closes or loses its connection right after Send cannot leave an empty chat
// with the message unsent. The body is POST /api/sessions plus a `prompt`
// object shaped like the run body; the reply is the new session's header, and
// clients attach to the run through GET /api/sessions/:id/run/stream. Repeating
// a launch with the same `id` and `prompt.clientMessageId` answers with the chat
// the first one started.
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

		var header types.SessionHeader
		start := func() error {
			// A chat left by a launch the server died in the middle of is reused.
			if req.ID != "" {
				prior, err := sessions.Header(req.ID)
				if err != nil {
					return err
				}
				if prior != nil && first.Prompt.ClientMessageID != "" {
					header = *prior
				}
			}
			created := header.ID == ""
			if created {
				var err error
				if header, err = sessions.WithOrigin(deviceOrigin(c)).Create(req); err != nil {
					return err
				}
			}
			prompt, err := bodyToPrompt(header.ID, first.Prompt)
			if err == nil {
				_, err = runs.StartRun(header.ID, prompt)
			}
			if err != nil && created {
				// The client still holds the message and will offer it again, so
				// the empty chat goes rather than piling up on every retry.
				if _, delErr := sessions.SoftDelete(header.ID); delErr != nil {
					slog.Warn("prompt launch: could not remove the empty chat", "session", header.ID, "error", delErr)
				} else if _, delErr := sessions.PermanentDelete(header.ID); delErr != nil {
					slog.Warn("prompt launch: could not remove the empty chat", "session", header.ID, "error", delErr)
				}
			}
			return err
		}
		repeated, err := runs.LaunchOnce(req.ID, strings.TrimSpace(first.Prompt.ClientMessageID), start)
		if err != nil {
			return sessionError(c, fiber.StatusBadRequest, err.Error())
		}
		if repeated {
			header.ID = req.ID
		}

		if fresh, err := sessions.Header(header.ID); err == nil && fresh != nil {
			header = *fresh
		} else if repeated {
			return sessionError(c, fiber.StatusConflict, "This chat was already started and has since been deleted.")
		}
		raw, err := protoMarshal.Marshal(sessionHeaderToProto(header, runs.IsActive(header.ID)))
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})
}
