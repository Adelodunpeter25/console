package routes

import (
	"crypto/sha256"
	"encoding/hex"
	draft "github.com/Adelodunpeter25/console/apps/server-go/internal/services/draft"
	"github.com/MoeForge/moego/json"
	"slices"
	"strings"

	"github.com/gofiber/fiber/v3"
	"google.golang.org/protobuf/proto"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	sessionSvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

const protoContentType = "application/x-protobuf"

// wantsBinary reports whether the client accepts protobuf. Binary is the
// default on the proto-backed GET routes; JSON is only for callers that
// explicitly ask for it (curl, debugging, a legacy client).
func wantsBinary(c fiber.Ctx) bool {
	for _, part := range strings.Split(c.Get("Accept"), ",") {
		if strings.TrimSpace(strings.SplitN(part, ";", 2)[0]) == "application/json" {
			return false
		}
	}
	return true
}

// isLazy reports whether the client asked for part of a chat to be left out
// (`lazy`, comma-separated: "scripts", "changes") and can load it later. Apps
// that do not know the parameter get everything.
func isLazy(c fiber.Ctx, part string) bool {
	return slices.Contains(strings.Split(c.Query("lazy"), ","), part)
}

// changesOnPage keeps the file changes made in the given turns. Rows from before
// changes were tied to a prompt are kept, since they cannot be placed.
func changesOnPage(changes []types.SessionFileChange, turns []*consolev1.TranscriptTurn) []types.SessionFileChange {
	shown := map[string]bool{"": true}
	for _, turn := range turns {
		shown[turn.GetId()] = true
		for _, event := range turn.GetRun().GetEvents() {
			if call := event.GetToolCall().GetCall(); call != nil {
				shown[call.GetId()] = true
			}
		}
	}
	kept := make([]types.SessionFileChange, 0, len(changes))
	for _, change := range changes {
		if shown[change.UserMessageID] || change.ToolCallID != nil && shown[*change.ToolCallID] {
			kept = append(kept, change)
		}
	}
	return kept
}

func backgroundWorkToProto(w background.Work) *consolev1.BackgroundWork {
	return &consolev1.BackgroundWork{
		Id: w.ID, SessionId: w.SessionID,
		ParentRunId:  optionalNonEmpty(w.ParentRunID),
		ParentCallId: optionalNonEmpty(w.ParentCallID),
		Kind:         string(w.Kind),
		Status:       string(w.Status),
		CreatedAt:    w.CreatedAt,
		StartedAt:    optionalNonEmpty(w.StartedAt),
		FinishedAt:   optionalNonEmpty(w.FinishedAt),
		Summary:      optionalNonEmpty(w.Summary),
		Error:        optionalNonEmpty(w.Error),
		Metadata:     w.Metadata,
	}
}

// omitKnown fingerprints the heavy parts of a bootstrap and drops the ones the
// client says it already holds. Content is compared rather than a cursor, so a
// turn edited, compacted or settled since is always sent again.
func omitKnown(body *consolev1.SessionBootstrapResponse, have, haveChanges string) error {
	known := map[string]bool{}
	for _, hash := range strings.Split(have, ",") {
		known[hash] = true
	}
	missing := make([]*consolev1.TranscriptTurn, 0, len(body.Turns))
	for _, turn := range body.Turns {
		hash, err := fingerprint(turn)
		if err != nil {
			return err
		}
		body.TurnHashes = append(body.TurnHashes, hash)
		if !known[hash] {
			missing = append(missing, turn)
		}
	}
	body.Turns = missing

	hash, err := fingerprint(&consolev1.SessionBootstrapResponse{Changes: body.Changes})
	if err != nil {
		return err
	}
	body.ChangesHash = hash
	if hash == haveChanges {
		body.Changes = nil
	}
	return nil
}

func fingerprint(m proto.Message) (string, error) {
	raw, err := proto.MarshalOptions{Deterministic: true}.Marshal(m)
	if err != nil {
		return "", err
	}
	sum := sha256.Sum256(raw)
	return hex.EncodeToString(sum[:8]), nil
}

// RegisterBootstrapRoutes serves the single request a client makes when it
// opens a chat: header, first message page, and every side panel in one
// response, so opening a session is one round trip instead of six.
func RegisterBootstrapRoutes(app *fiber.App, sessions *services.SessionService, runs *run.Service, drafts *draft.Service) {
	app.Get("/api/sessions/:id/bootstrap", func(c fiber.Ctx) error {
		id := c.Params("id")

		active := runs.IsActive(id)
		result, err := sessions.LoadTurns(id, 5, 0, active, isLazy(c, "scripts"))
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if result == nil {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		// Settle a stale working state like GET /:id does: a chat whose run
		// is gone is done. Status-only, so the sidebar order does not move.
		if staleRunStatus(result.Header, active) {
			origin, _ := DeviceIDFromContext(c)
			if err := sessions.WithOrigin(origin).UpdateStatusOnly(id, "done"); err == nil {
				result.Header.Status = "done"
				result.Header.Unread = sessionSvc.IsUnread(result.Header)
			}
		}
		header := sessionHeaderToProto(result.Header, active)

		changes, err := sessions.GetSessionFileChangesWithoutDiff(id, -1)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		listed, partial := changes, false
		if isLazy(c, "changes") {
			listed = changesOnPage(changes, result.Turns)
			partial = len(listed) < len(changes)
		}
		changeRows := sessionFileChangesToProto(listed)

		suggestions, err := sessions.GetSessionSuggestions(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}

		queue, err := runs.QueuedPrompts(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}

		work := runs.BackgroundWorkManager().List(id)

		stored, err := drafts.Get(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}

		pending := runs.PendingQuestions(id)
		pendingQuestions := make([]*consolev1.AskQuestionRequest, 0, len(pending))
		for _, q := range pending {
			pendingQuestions = append(pendingQuestions, run.AskToProto(q))
		}

		var summary *consolev1.FileChangeSummary
		if len(changes) > 0 {
			summary = fileChangeSummary(changes)
		}

		if wantsBinary(c) {
			queued := make([]*consolev1.QueuedPrompt, 0, len(queue))
			for i := range queue {
				queued = append(queued, run.QueuedPromptToProto(&queue[i]))
			}
			rows := make([]*consolev1.BackgroundWork, 0, len(work))
			for _, w := range work {
				rows = append(rows, backgroundWorkToProto(w))
			}
			body := &consolev1.SessionBootstrapResponse{
				Header: header, Turns: result.Turns, HasMore: result.HasMore,
				NextCursor: result.NextCursor, Changes: changeRows,
				Suggestions: suggestions, QueuedPrompts: queued, BackgroundWork: rows,
				Draft: stored, PendingQuestions: pendingQuestions,
				FileChangeSummary: summary, ChangesPartial: partial,
			}
			if err := omitKnown(body, c.Query("have"), c.Query("haveChanges")); err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			raw, err := proto.Marshal(body)
			if err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			c.Set("Content-Type", protoContentType)
			return c.Send(raw)
		}

		// JSON remains the default. Every key is present; an absent draft is
		// a literal JSON null rather than an empty proto message.
		headerRaw, err := protoMarshal.Marshal(header)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		changesData, err := marshalProtoList(changeRows)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		queuedPrompts := make([]any, 0, len(queue))
		for i := range queue {
			item, err := run.QueuedPromptData(&queue[i])
			if err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			queuedPrompts = append(queuedPrompts, item)
		}
		var draft json.RawMessage = json.RawMessage("null")
		if stored != nil {
			raw, err := protoMarshal.Marshal(stored)
			if err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			draft = raw
		}

		turnsData, err := marshalProtoList(result.Turns)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		pendingData, err := marshalProtoList(pendingQuestions)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		data := fiber.Map{
			"header":           json.RawMessage(headerRaw),
			"turns":            turnsData,
			"hasMore":          result.HasMore,
			"nextCursor":       result.NextCursor,
			"changes":          changesData,
			"suggestions":      suggestions,
			"queuedPrompts":    queuedPrompts,
			"backgroundWork":   work,
			"draft":            draft,
			"pendingQuestions": pendingData,
			"changesPartial":   partial,
		}
		if summary != nil {
			summaryRaw, err := protoMarshal.Marshal(summary)
			if err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			data["fileChangeSummary"] = json.RawMessage(summaryRaw)
		}
		return c.JSON(fiber.Map{"success": true, "data": data})
	})
}
