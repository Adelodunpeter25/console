// Box launch routes (POST /api/sessions/with-box).
//
// A box launch creates the session row first, copies the project folder in
// the background, then runs the stored first prompt. Clients read the
// launch state from the session header and attach to the normal run stream.
package routes

import (
	"strings"

	"github.com/gofiber/fiber/v2"

	"github.com/MoeForge/moego/json"

	boxsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

type boxLaunchBody struct {
	Cwd           string  `json:"cwd"`
	ProjectID     *string `json:"projectId"`
	Title         string  `json:"title"`
	ModelID       string  `json:"modelId"`
	Provider      string  `json:"provider"`
	ApprovalMode  string  `json:"approvalMode"`
	ThinkingLevel *string `json:"thinkingLevel"`
	// A box request must not carry a worktree: the two are exclusive.
	Worktree json.RawMessage `json:"worktree"`
	Prompt   struct {
		Prompt       string   `json:"prompt"`
		ContextFiles []string `json:"contextFiles"`
		Attachments  []struct {
			Data     string `json:"data"`
			MimeType string `json:"mimeType"`
		} `json:"attachments"`
		ModelID      string `json:"modelId"`
		Provider     string `json:"provider"`
		ApprovalMode string `json:"approvalMode"`
		Thinking     string `json:"thinkingLevel"`
	} `json:"prompt"`
}

func boxPrompt(body boxLaunchBody) services.LaunchPrompt {
	p := services.LaunchPrompt{
		Text: body.Prompt.Prompt, ContextFiles: body.Prompt.ContextFiles,
		ModelID: body.Prompt.ModelID, Provider: body.Prompt.Provider,
		ApprovalMode: body.Prompt.ApprovalMode, Thinking: body.Prompt.Thinking,
	}
	for _, a := range body.Prompt.Attachments {
		p.Attachments = append(p.Attachments, services.LaunchAttachment{Data: a.Data, MimeType: a.MimeType})
	}
	return p
}

// startBoxProvision registers and starts a box copy. An empty prompt means
// the session was created without an immediate run (plain create with box).
func startBoxProvision(sessions *services.SessionService, runs *run.Service, id, source string, prompt services.LaunchPrompt) {
	services.WorktreeLaunches.Start(id, services.LaunchBox, source, types.CreateWorktreeSpec{}, prompt)
	go runBoxLaunch(sessions, runs, services.SessionLaunch{
		SessionID: id, Kind: services.LaunchBox, Source: source, Prompt: prompt,
		State: services.LaunchProvisioning,
	})
}

func runBoxLaunch(sessions *services.SessionService, runs *run.Service, launch services.SessionLaunch) {
	header, err := sessions.Header(launch.SessionID)
	if err != nil || header == nil {
		services.WorktreeLaunches.MarkFailed(launch.SessionID, "session not found")
		return
	}
	if header.Box == nil {
		info, err := boxsvc.Create(launch.Source)
		if err != nil {
			services.WorktreeLaunches.MarkFailed(launch.SessionID, err.Error())
			return
		}
		if _, err := sessions.AttachBox(launch.SessionID, info); err != nil {
			_ = boxsvc.Remove(info.Path)
			services.WorktreeLaunches.MarkFailed(launch.SessionID, err.Error())
			return
		}
	}
	if strings.TrimSpace(launch.Prompt.Text) == "" {
		services.WorktreeLaunches.Clear(launch.SessionID)
		return
	}
	prompt := run.Prompt{
		Text: strings.TrimSpace(launch.Prompt.Text), ContextFiles: launch.Prompt.ContextFiles,
		ModelID: launch.Prompt.ModelID, Provider: launch.Prompt.Provider,
		ApprovalMode: launch.Prompt.ApprovalMode, Thinking: launch.Prompt.Thinking,
	}
	for _, a := range launch.Prompt.Attachments {
		prompt.Attachments = append(prompt.Attachments, run.Attachment{Data: a.Data, MimeType: a.MimeType})
	}
	if _, err := runs.StartRun(launch.SessionID, prompt); err != nil {
		services.WorktreeLaunches.MarkFailed(launch.SessionID, err.Error())
		return
	}
	services.WorktreeLaunches.Clear(launch.SessionID)
}

func RegisterBoxLaunchRoutes(app *fiber.App, sessions *services.SessionService, runs *run.Service) {
	app.Post("/api/sessions/with-box", func(c *fiber.Ctx) error {
		if !boxsvc.Supported() {
			return sessionError(c, fiber.StatusBadRequest, boxsvc.ErrUnsupported.Error())
		}
		var body boxLaunchBody
		if err := json.Unmarshal(c.Body(), &body); err != nil {
			return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
		}
		if len(body.Worktree) > 0 {
			return sessionError(c, fiber.StatusBadRequest, services.ErrBoxWorktreeConflict.Error())
		}
		if body.Cwd == "" {
			return sessionError(c, fiber.StatusBadRequest, "Field 'cwd' is required.")
		}
		if strings.TrimSpace(body.Prompt.Prompt) == "" {
			return sessionError(c, fiber.StatusBadRequest, "Field 'prompt.prompt' is required.")
		}

		origin, _ := DeviceIDFromContext(c)
		header, err := sessions.WithOrigin(origin).Create(types.CreateSessionOptions{
			Title: body.Title, Cwd: body.Cwd, ProjectID: body.ProjectID,
			ModelID: body.ModelID, Provider: body.Provider,
			ApprovalMode: body.ApprovalMode, ThinkingLevel: body.ThinkingLevel,
		})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		prompt := boxPrompt(body)
		startBoxProvision(sessions, runs, header.ID, body.Cwd, prompt)

		raw, err := protoMarshal.Marshal(sessionHeaderToProto(header, runs.IsActive(header.ID)))
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	app.Post("/api/sessions/:id/with-box/retry", func(c *fiber.Ctx) error {
		id := c.Params("id")
		launch, ok := services.WorktreeLaunches.TakeFailedOf(id, services.LaunchBox)
		if !ok {
			if existing := services.WorktreeLaunches.Get(id); existing != nil {
				return sessionError(c, fiber.StatusConflict, "Box launch is already in progress.")
			}
			return sessionError(c, fiber.StatusNotFound, "No failed box launch for session '"+id+"'.")
		}
		go runBoxLaunch(sessions, runs, *launch)
		return c.JSON(fiber.Map{"success": true})
	})
}
