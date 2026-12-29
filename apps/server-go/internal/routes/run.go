// Agent run routes: run,
// attach-to-stream, abort, queue, steer, answer.
package routes

import (
	"context"
	"errors"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/MoeForge/moego/json"
	"strconv"
	"strings"
	"time"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jobs"
	terminalsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/slowpath"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

type runPromptBody struct {
	Prompt       string   `json:"prompt"`
	ContextFiles []string `json:"contextFiles"`
	ModelID      string   `json:"modelId"`
	Provider     string   `json:"provider"`
	ApprovalMode string   `json:"approvalMode"`
	Thinking     string   `json:"thinkingLevel"`
	Attachments  []struct {
		Data     string `json:"data"`
		Path     string `json:"path"`
		MimeType string `json:"mimeType"`
	} `json:"attachments"`
	Annotations     []types.BrowserAnnotation `json:"annotations"`
	ClientMessageID string                    `json:"clientMessageId"`
}

// bodyToPrompt builds the run prompt. An attachment is either inline base64
// `data` or a `path` the composer already uploaded to this session, which is
// read back here so the run request itself stays small.
func bodyToPrompt(sessionID string, body runPromptBody) (run.Prompt, error) {
	dto := run.Prompt{
		Text: strings.TrimSpace(body.Prompt), ContextFiles: body.ContextFiles,
		ModelID: body.ModelID, Provider: body.Provider,
		ApprovalMode: body.ApprovalMode, Thinking: body.Thinking,
		Annotations: body.Annotations, ClientMessageID: strings.TrimSpace(body.ClientMessageID),
	}
	for _, a := range body.Attachments {
		data := a.Data
		if a.Path != "" {
			loaded, err := readUploadedImage(sessionID, a.Path)
			if err != nil {
				return run.Prompt{}, err
			}
			data = loaded
		}
		dto.Attachments = append(dto.Attachments, run.Attachment{Data: data, MimeType: a.MimeType})
	}
	return dto, nil
}

func RegisterRunRoutes(app *fiber.App, runs *run.Service) {
	// POST /api/sessions/:id/run — start a run and stream its events.
	app.Post("/api/sessions/:id/run", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		var body runPromptBody
		if err := c.Bind().Body(&body); err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Invalid request body."})
		}
		if strings.TrimSpace(body.Prompt) == "" {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Field 'prompt' is required."})
		}
		prompt, promptErr := bodyToPrompt(sessionID, body)
		if promptErr != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": promptErr.Error()})
		}
		hub, repeated, err := runs.SendRun(sessionID, prompt)
		if err != nil {
			if locked, reply := chatLocked(c, err); locked {
				return reply
			}
			switch {
			case errors.Is(err, run.ErrAlreadySent):
				// The first response was lost and the run is over: tell the
				// client to refetch, then end like any finished run.
				return streamSSEFrom(c, slowpath.SourceRun, func(sse *sseStream) {
					if sse.Send("streamReset", `{"type":"streamReset"}`) == nil {
						_ = sse.Send("sessionEnd", `{"type":"sessionEnd"}`)
					}
				})
			case errors.Is(err, run.ErrActive):
				return c.Status(fiber.StatusConflict).JSON(fiber.Map{"success": false, "error": err.Error()})
			case errors.Is(err, run.ErrNoSession):
				return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": err.Error()})
			case strings.HasPrefix(err.Error(), "Unknown provider"):
				return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": err.Error()})
			default:
				return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
			}
		}
		pingEvery, encode := negotiatePing(c), frameEncoder(c)
		return streamSSEFrom(c, slowpath.SourceRun, func(sse *sseStream) {
			var since *int64
			if repeated {
				since = new(int64)
			}
			pumpHub(sse, hub, since, pingEvery, encode)
		})
	})

	// GET /api/sessions/:id/run/stream — attach to an in-flight run.
	// ?since=<seq> replays buffered events newer than seq after a
	// streamReset frame, also for a run that finished moments ago. 409 when
	// no run is active.
	app.Get("/api/sessions/:id/run/stream", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		var since *int64
		if raw := strings.TrimSpace(c.Query("since")); raw != "" {
			parsed, err := parseSince(raw)
			if err != nil {
				return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Field 'since' must be a non-negative integer."})
			}
			since = &parsed
		}
		hub := runs.Hub(sessionID)
		if hub == nil && since != nil {
			// A client that already saw the end must hear 409, or it reconnects.
			if settled := runs.SettledHub(sessionID); settled != nil && settled.HasAfter(*since) {
				hub = settled
			}
		}
		if hub == nil {
			return c.Status(fiber.StatusConflict).JSON(fiber.Map{"success": false, "error": "No active run for session '" + sessionID + "'."})
		}
		pingEvery, encode := negotiatePing(c), frameEncoder(c)
		return streamSSEFrom(c, slowpath.SourceRun, func(sse *sseStream) {
			pumpHub(sse, hub, since, pingEvery, encode)
		})
	})

	app.Get("/api/sessions/:id/background-work", func(c fiber.Ctx) error {
		items := runs.BackgroundWorkManager().List(c.Params("id"))
		return c.JSON(fiber.Map{"success": true, "data": items})
	})
	app.Get("/api/sessions/:id/background-work/:workId", func(c fiber.Ctx) error {
		item, err := runs.BackgroundWorkManager().Get(c.Params("workId"), c.Params("id"))
		if err != nil {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		return c.JSON(fiber.Map{"success": true, "data": item})
	})
	app.Post("/api/sessions/:id/background-work/:workId/cancel", func(c fiber.Ctx) error {
		item, err := runs.BackgroundWorkManager().Cancel(c.Params("workId"), c.Params("id"))
		if err != nil {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		return c.JSON(fiber.Map{"success": true, "data": item})
	})
	// GET /api/sessions/:id/background-work/:workId/output/stream — live
	// output for a detached shell, replacing client polling. Each `output`
	// frame carries the same fields as the paged route: stdout is only what is
	// new since `nextCursor` of the previous frame, stderr is present only when
	// it changed, and `status` is always current. The stream closes after the
	// frame that reports the shell is no longer running. `?cursor=` resumes.
	app.Get("/api/sessions/:id/background-work/:workId/output/stream", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		work, err := runs.BackgroundWorkManager().Get(c.Params("workId"), sessionID)
		if err != nil {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		jobID := work.Metadata["job_id"]
		jobs := runs.BashJobs()
		if work.Kind != background.KindShell || jobID == "" || jobs == nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Background work has no shell job."})
		}
		if _, err := jobs.Status(jobID, sessionID); err != nil {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		cursor := fiber.Query[int](c, "cursor", 0)
		return streamSSEFrom(c, slowpath.SourceRun, func(sse *sseStream) {
			_ = jobs.StreamOutput(sse.Context(), jobID, sessionID, cursor,
				func(chunk terminalsvc.BashJobChunk) error {
					frame := fiber.Map{
						"stdout":     chunk.Stdout,
						"nextCursor": chunk.NextCursor,
						"truncated":  chunk.Truncated,
						"status":     chunk.Snapshot.Status,
						"exitCode":   chunk.Snapshot.ExitCode,
						"timedOut":   chunk.Snapshot.TimedOut,
					}
					if chunk.Stderr != nil {
						frame["stderr"] = *chunk.Stderr
					}
					return sse.Send("output", mustJSON(frame))
				},
				sse.Ping,
			)
		})
	})
	// GET /api/sessions/:id/background-work/:workId/output — paged stdout and
	// the buffered stderr tail for a detached shell. Mobile polls this while
	// its background-shell output sheet is open; the desktop uses the bashJob
	// tool for the same data.
	app.Get("/api/sessions/:id/background-work/:workId/output", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		work, err := runs.BackgroundWorkManager().Get(c.Params("workId"), sessionID)
		if err != nil {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		jobID := work.Metadata["job_id"]
		jobs := runs.BashJobs()
		if work.Kind != background.KindShell || jobID == "" || jobs == nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Background work has no shell job."})
		}
		out, err := jobs.Output(jobID, sessionID, fiber.Query[int](c, "cursor", 0), fiber.Query[int](c, "limit", 50000))
		if err != nil {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{
			"stdout":     out.Stdout,
			"stderr":     out.Stderr,
			"nextCursor": out.NextCursor,
			"truncated":  out.Truncated,
			"status":     out.Snapshot.Status,
			"exitCode":   out.Snapshot.ExitCode,
			"timedOut":   out.Snapshot.TimedOut,
		}})
	})

	// GET /api/sessions/:id/context — estimated context-window occupancy
	// for the footer ring. Served from the per-session cache when the
	// message count hasn't moved; recomputed otherwise.
	app.Get("/api/sessions/:id/context", func(c fiber.Ctx) error {
		snap, err := runs.ContextUsage(c.Context(), c.Params("id"))
		if err != nil {
			if errors.Is(err, run.ErrNoSession) {
				return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "Session not found."})
			}
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		raw, err := protoMarshal.Marshal(run.SnapshotToProto(snap))
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// POST /api/sessions/:id/compact — compact the history now. 409 while a
	// run is active or a compact is already running, 422 when there is nothing to shrink.
	app.Post("/api/sessions/:id/compact", func(c fiber.Ctx) error {
		id := c.Params("id")
		if locked, reply := chatLocked(c, runs.MoveLock(id)); locked {
			return reply
		}
		return runOrStart(c, "compact", id, func(jobs.Report) jobs.Outcome {
			err := runs.Compact(context.Background(), id)
			switch {
			case err == nil:
				return jobs.Outcome{Status: fiber.StatusOK, Body: fiber.Map{"success": true}}
			case errors.Is(err, run.ErrNoSession):
				return jobFailed(fiber.StatusNotFound, errors.New("Session not found."))
			case errors.Is(err, run.ErrActive):
				return jobFailed(fiber.StatusConflict, errors.New("A run is active."))
			case errors.Is(err, run.ErrCompacting):
				return jobFailed(fiber.StatusConflict, errors.New("Already compacting."))
			case errors.Is(err, run.ErrNothingToCompact):
				return jobFailed(fiber.StatusUnprocessableEntity, errors.New("Nothing to compact."))
			}
			return jobFailed(fiber.StatusInternalServerError, err)
		})
	})

	// POST /api/sessions/:id/abort — cancel the active run. Queued prompts
	// survive: each starts as its own run once this one settles.
	app.Post("/api/sessions/:id/abort", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		// Stop also ends the session's background shells and subagents, which
		// can outlive the run, so it succeeds even with no active run.
		aborted := runs.Abort(sessionID)
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"sessionId": sessionID, "aborted": aborted}})
	})

	// POST /api/sessions/:id/answer — answer a pending agent question.
	app.Post("/api/sessions/:id/answer", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		var body struct {
			RequestID string `json:"requestId"`
			Answer    any    `json:"answer"`
		}
		if err := c.Bind().Body(&body); err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Invalid request body."})
		}
		answer, ok := parseAnswer(body.Answer)
		if !ok {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Field 'answer' must be a string or string array."})
		}
		if !runs.AnswerQuestion(sessionID, body.RequestID, answer) {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "No pending question for requestId '" + body.RequestID + "'."})
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"answered": true}})
	})

	// POST /api/sessions/:id/queue — add a prompt to the queue; queued
	// prompts run oldest first as each turn settles.
	app.Post("/api/sessions/:id/queue", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		var body runPromptBody
		if err := c.Bind().Body(&body); err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Invalid request body."})
		}
		if strings.TrimSpace(body.Prompt) == "" {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Field 'prompt' is required."})
		}
		prompt, promptErr := bodyToPrompt(sessionID, body)
		if promptErr != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": promptErr.Error()})
		}
		queued, err := runs.SendQueue(sessionID, prompt)
		if err != nil {
			return queueError(c, sessionID, err)
		}
		data, err := run.QueuedPromptData(queued)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": data})
	})

	// POST /api/sessions/:id/send — start a run or queue the prompt, whichever the
	// chat is ready for; a conductor's running turn takes it in at its next step.
	// A started run is followed on /run/stream.
	app.Post("/api/sessions/:id/send", conductorOnly(func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		var body runPromptBody
		if err := c.Bind().Body(&body); err != nil {
			return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
		}
		if strings.TrimSpace(body.Prompt) == "" {
			return sessionError(c, fiber.StatusBadRequest, "Field 'prompt' is required.")
		}
		prompt, err := bodyToPrompt(sessionID, body)
		if err != nil {
			return sessionError(c, fiber.StatusBadRequest, err.Error())
		}
		queued, err := runs.Send(sessionID, prompt)
		if err != nil {
			return queueError(c, sessionID, err)
		}
		data, err := run.QueuedPromptData(queued)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"started": queued == nil, "queuedPrompt": data}})
	}))

	// PUT /api/sessions/:id/queue — edit the prompt that runs next, in place.
	app.Put("/api/sessions/:id/queue", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		var body runPromptBody
		if err := c.Bind().Body(&body); err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Invalid request body."})
		}
		if strings.TrimSpace(body.Prompt) == "" {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Field 'prompt' is required."})
		}
		prompt, promptErr := bodyToPrompt(sessionID, body)
		if promptErr != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": promptErr.Error()})
		}
		updated, err := runs.EditQueuedPrompt(sessionID, prompt)
		if err != nil {
			return queueError(c, sessionID, err)
		}
		if updated == nil {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "No queued prompt found for session '" + sessionID + "'."})
		}
		data, err := run.QueuedPromptData(updated)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": data})
	})

	// GET /api/sessions/:id/queue — fetch the prompt that runs next, if any.
	app.Get("/api/sessions/:id/queue", func(c fiber.Ctx) error {
		queued, err := runs.QueuedPrompt(c.Params("id"))
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		data, err := run.QueuedPromptData(queued)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": data})
	})

	// DELETE /api/sessions/:id/queue/:queueId — discard one queued prompt.
	app.Delete("/api/sessions/:id/queue/:queueId", func(c fiber.Ctx) error {
		deleted, err := runs.RemoveQueuedPrompt(c.Params("id"), c.Params("queueId"))
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"deleted": deleted}})
	})

	// DELETE /api/sessions/:id/queue — discard every queued prompt.
	app.Delete("/api/sessions/:id/queue", func(c fiber.Ctx) error {
		deleted, err := runs.ClearQueuedPrompt(c.Params("id"))
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"deleted": deleted}})
	})

	// POST /api/sessions/:id/steer — halt the run and stage body to start
	// as the next turn as soon as the aborted run settles. When idle the
	// prompt starts as a fresh run instead: one call, steered either way.
	app.Post("/api/sessions/:id/steer", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		var body runPromptBody
		if err := c.Bind().Body(&body); err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Invalid request body."})
		}
		if strings.TrimSpace(body.Prompt) == "" && len(body.Attachments) == 0 && len(body.Annotations) == 0 {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Field 'prompt' is required."})
		}
		prompt, promptErr := bodyToPrompt(sessionID, body)
		if promptErr != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": promptErr.Error()})
		}
		steered, err := runs.SendSteer(sessionID, prompt)
		if err != nil {
			return queueError(c, sessionID, err)
		}
		if !steered {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "No active run found for session '" + sessionID + "'."})
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"steered": true}})
	})

	// POST /api/sessions/:id/steer/:queueId — steer a staged prompt by id.
	// The server pops it itself: no delete-then-steer, no body to rebuild.
	// Idle starts it as a fresh run (send-now); running pivots the turn.
	// A missing id is a 404 the client resolves by dropping its card.
	app.Post("/api/sessions/:id/steer/:queueId", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		queueID := c.Params("queueId")
		steered, err := runs.SteerQueued(sessionID, queueID)
		if err != nil {
			if errors.Is(err, run.ErrQueuedNotFound) {
				return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "Queued prompt not found for session '" + sessionID + "'."})
			}
			return queueError(c, sessionID, err)
		}
		if !steered {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "Queued prompt not found for session '" + sessionID + "'."})
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"steered": true}})
	})
}

// queueError maps queue storage errors: missing session → 404.
func queueError(c fiber.Ctx, sessionID string, err error) error {
	if locked, reply := chatLocked(c, err); locked {
		return reply
	}
	if errors.Is(err, run.ErrNoSession) {
		return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "No session found for id '" + sessionID + "'."})
	}
	return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
}

// parseAnswer maps the answer union (string | string[]) to AskAnswer.
func parseAnswer(raw any) (tools.AskAnswer, bool) {
	switch v := raw.(type) {
	case string:
		return tools.AskAnswer{Text: v}, true
	case []any:
		answer := tools.AskAnswer{}
		for _, item := range v {
			s, ok := item.(string)
			if !ok {
				return tools.AskAnswer{}, false
			}
			answer.Multi = append(answer.Multi, s)
		}
		return answer, true
	default:
		return tools.AskAnswer{}, false
	}
}

// textOnceHeader is sent by clients that can rebuild a step's closing frame from
// the text streamed before it (see run.StepText). Others get the text again.
const textOnceHeader = "X-Text-Once"

type encodeFrame func(run.Frame) (name string, body any, drop bool)

// frameEncoder picks how one connection's frames are written.
func frameEncoder(c fiber.Ctx) encodeFrame {
	if c.Get(textOnceHeader) == "" {
		return func(f run.Frame) (string, any, bool) { return run.WireFrame(f.Event) }
	}
	return new(run.StepText).WireFrame
}

// deltaWindow is the shortest gap between two frames of model text.
const deltaWindow = 60 * time.Millisecond

// pumpHub streams live frames until the hub settles, then closes silently:
// the terminal sessionEnd hub event is the
// desktop's run-completion signal, so no extra terminal frame is needed.
// Send errors (client gone) end the pump; the server-side run continues.
func pumpHub(sse *sseStream, hub *run.Hub, since *int64, pingEvery time.Duration, encode encodeFrame) {
	id, ch, replay := hub.Subscribe(since)
	if ch == nil && since != nil {
		// The run settled just before this resume: the refetch has it all.
		if sse.Send("streamReset", `{"type":"streamReset"}`) == nil {
			_ = sse.Send("sessionEnd", `{"type":"sessionEnd"}`)
		}
		return
	}
	if ch == nil {
		_ = sse.Send("error", mustJSON(fiber.Map{"type": "error", "error": fiber.Map{"message": "Run already settled."}}))
		return
	}
	defer hub.Unsubscribe(id)
	// A cursor that cannot be replayed tells the client to refetch instead
	// of leaving a silent hole: below the ring's start (frames were evicted)
	// or from another run's hub.
	if since != nil && !hub.CanReplay(*since) {
		if err := sse.Send("streamReset", `{"type":"streamReset"}`); err != nil {
			return
		}
	}
	for _, f := range run.MergeDeltas(replay) {
		if err := sendFrame(sse, f, encode); err != nil {
			return
		}
	}
	if err := sse.Flush(); err != nil {
		return
	}
	// Heartbeat comment frames keep the connection alive through long
	// silent stretches (a question awaiting the user, slow tools); SSE
	// parsers ignore comments.
	ping := time.NewTicker(pingEvery)
	defer ping.Stop()
	var lastFlush time.Time
	for {
		var batch []run.Frame
		select {
		case <-sse.Done():
			return
		case <-ping.C:
			if err := sse.Ping(); err != nil {
				return
			}
			continue
		case next, ok := <-ch:
			if !ok {
				return
			}
			batch = append(batch, next)
		}
		// Collect what the run has already queued, and hold text deltas until
		// deltaWindow has passed since the last flush, so fast model output
		// goes out as a few larger frames. Anything else ends the wait.
		closed := false
		var window <-chan time.Time
		if wait := deltaWindow - time.Since(lastFlush); wait > 0 && run.IsDelta(batch[0]) {
			window = time.After(wait)
		}
		for more := true; more && !closed; {
			if window != nil && run.IsDelta(batch[len(batch)-1]) {
				select {
				case <-sse.Done():
					return
				case <-window:
					window = nil
				case next, ok := <-ch:
					if ok {
						batch = append(batch, next)
					} else {
						closed = true
					}
				}
				continue
			}
			select {
			case next, ok := <-ch:
				if ok {
					batch = append(batch, next)
				} else {
					closed = true
				}
			default:
				more = false
			}
		}
		for _, f := range run.MergeDeltas(batch) {
			if err := sendFrame(sse, f, encode); err != nil {
				return
			}
		}
		if err := sse.Flush(); err != nil {
			return
		}
		lastFlush = time.Now()
		if closed {
			return
		}
	}
}

// sendFrame translates one hub event into the desktop wire shape:
// {"type": <event>, ...payload}, prefixed with an `id:` line carrying the hub
// sequence so a reconnecting client can resume from ?since=<seq>. Internal-only
// kinds (token accounting, raw provider deltas) are dropped; the desktop
// cannot parse them.
func sendFrame(sse *sseStream, f run.Frame, encode encodeFrame) error {
	name, body, drop := encode(f)
	if drop {
		return nil
	}
	return sse.SendSeqJSON(name, f.Seq, body)
}

// parseSince reads a non-negative integer cursor. Digit checks keep "+1" out;
// ParseInt rejects values that would overflow int64 instead of silently
// wrapping one into a negative that replays the whole ring.
func parseSince(raw string) (int64, error) {
	for i := 0; i < len(raw); i++ {
		if raw[i] < '0' || raw[i] > '9' {
			return 0, errors.New("not a non-negative integer")
		}
	}
	v, err := strconv.ParseInt(raw, 10, 64)
	if err != nil {
		return 0, errors.New("cursor out of range")
	}
	return v, nil
}
