// Prompt launch route (POST /api/sessions/with-prompt).
//
// Creates a chat and starts its first run in one request, so a client that
// closes or loses its connection right after Send cannot leave an empty chat
// with the message unsent. The body is POST /api/sessions plus a `prompt`
// object shaped like the run body; the reply is the new session's header, and
// clients attach to the run through GET /api/sessions/:id/run/stream. Repeating
// a launch with the same `id` and `prompt.clientMessageId` answers with the chat
// the first one started.
//
// With ?stream=1 a successful launch answers as the run's SSE stream instead:
// a "session" event carrying the same header, then the run's frames from
// since=0, saving the client the separate attach round trip. Failures still
// answer with JSON, and an old server ignores the query, so clients check the
// Content-Type.
//
// The body may also be multipart/form-data: a "json" part holding the usual
// body and "file" parts stored like POST /api/sessions/:id/uploads, whose
// paths are appended to the prompt as @mentions and contextFiles.
package routes

import (
	"log/slog"
	"mime/multipart"
	"strings"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/slowpath"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

func RegisterPromptLaunchRoutes(app *fiber.App, sessions *services.SessionService, runs *run.Service) {
	app.Post("/api/sessions/with-prompt", func(c fiber.Ctx) error {
		body := c.Body()
		var files []*multipart.FileHeader
		if strings.HasPrefix(c.Get(fiber.HeaderContentType), fiber.MIMEMultipartForm) {
			form, err := c.MultipartForm()
			if err != nil || len(form.Value["json"]) != 1 {
				return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
			}
			body, files = []byte(form.Value["json"][0]), form.File["file"]
		}
		var req types.CreateSessionOptions
		var first struct {
			Prompt runPromptBody `json:"prompt"`
		}
		if json.Unmarshal(body, &req) != nil || json.Unmarshal(body, &first) != nil {
			return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
		}
		if strings.TrimSpace(first.Prompt.Prompt) == "" && len(files) == 0 {
			return sessionError(c, fiber.StatusBadRequest, "Field 'prompt.prompt' is required.")
		}
		if req.Box || req.Worktree != nil {
			return sessionError(c, fiber.StatusBadRequest, "Use with-box or with-worktree for this chat.")
		}
		req.ProjectNull = bodyFieldIsNull(body, "projectId")
		// Files go to the holding area a new chat's composer uploads to, then
		// ride the prompt as @path mentions exactly like composer uploads do.
		for _, file := range files {
			if file.Size > uploadMaxBytes {
				return sessionError(c, fiber.StatusRequestEntityTooLarge, "File is too large (50 MB limit).")
			}
			stored, err := writeUpload(utils.UnsentUploadID, file)
			if err != nil {
				if err == errUploadTooLarge {
					return sessionError(c, fiber.StatusRequestEntityTooLarge, "File is too large (50 MB limit).")
				}
				slog.Warn("prompt launch: file upload failed", "error", err)
				return sessionError(c, fiber.StatusInternalServerError, "Failed to store uploaded file.")
			}
			text := strings.TrimRight(first.Prompt.Prompt, " \n")
			if text != "" {
				text += " "
			}
			first.Prompt.Prompt = text + "@" + stored.Path
			first.Prompt.ContextFiles = append(first.Prompt.ContextFiles, stored.Path)
		}

		var header types.SessionHeader
		var hub *run.Hub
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
				hub, err = runs.StartRun(header.ID, prompt)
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
		if c.Query("stream") != "1" {
			return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
		}
		if hub == nil {
			hub = runs.Hub(header.ID)
		}
		if hub == nil {
			if settled := runs.SettledHub(header.ID); settled != nil && settled.HasAfter(0) {
				hub = settled
			}
		}
		pingEvery, encode := negotiatePing(c), frameEncoder(c)
		return streamSSEFrom(c, slowpath.SourceRun, func(sse *sseStream) {
			if sse.Send("session", string(raw)) != nil {
				return
			}
			if hub == nil {
				// A repeat of a launch whose run is over: the refetch has it all.
				if sse.Send("streamReset", `{"type":"streamReset"}`) == nil {
					_ = sse.Send("sessionEnd", `{"type":"sessionEnd"}`)
				}
				return
			}
			pumpHub(sse, hub, new(int64), pingEvery, encode)
		})
	})
}
