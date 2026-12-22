package routes

import (
	"errors"
	"fmt"
	"github.com/MoeForge/moego/json"
	"os"
	"path/filepath"
	"strconv"

	"github.com/gofiber/fiber/v3"
	"google.golang.org/protobuf/proto"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/titles"
	boxsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	diffsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/diff"
	fssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jobs"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// subagentToProto converts a service row to the canonical wire type.
// Activity args cross as raw JSON bytes; counts narrow to int32.
func subagentToProto(s types.SubagentInfo) *consolev1.SubagentInfo {
	out := &consolev1.SubagentInfo{
		SubagentId: s.SubagentID, ParentToolCallId: s.ParentToolCallID,
		Name: s.Name, Role: s.Role, Prompt: s.Prompt,
		CurrentTurn: int32(s.CurrentTurn),
		Status:      s.Status, CreatedAt: s.CreatedAt, UpdatedAt: s.UpdatedAt,
	}
	if s.Summary != nil {
		out.Summary = s.Summary
	}
	if s.Error != nil {
		out.Error = s.Error
	}
	for _, a := range s.Activities {
		item := &consolev1.SubagentActivityItem{
			TurnIndex: int32(a.TurnIndex), ToolCallId: a.ToolCallID,
			ToolName: a.ToolName, Status: a.Status,
		}
		if a.Summary != nil {
			item.Summary = a.Summary
		}
		if len(a.Args) > 0 {
			item.Args = append([]byte(nil), a.Args...)
		}
		if a.Error != nil {
			item.Error = a.Error
		}
		out.Activities = append(out.Activities, item)
	}
	return out
}

func sessionBoxToProto(b *types.SessionBox) *consolev1.SessionBox {
	if b == nil {
		return nil
	}
	return &consolev1.SessionBox{Path: b.Path, Source: b.Source, Name: b.Name}
}

// sessionFileChangeToProto converts a file-change row to the canonical
// wire type. Counts narrow to uint32 and stay JSON numbers.
func sessionFileChangeToProto(c types.SessionFileChange) *consolev1.SessionFileChange {
	out := &consolev1.SessionFileChange{
		Path: c.Path, TurnIndex: uint32(c.TurnIndex), UserMessageId: c.UserMessageID, Status: c.Status,
		Additions: uint32(c.Additions), Deletions: uint32(c.Deletions),
		Reviewed: c.Reviewed, UpdatedAt: c.UpdatedAt,
	}
	if c.ToolCallID != nil {
		out.ToolCallId = c.ToolCallID
	}
	icon := fssvc.FileIconKey(c.Path)
	out.IconKey = &icon
	return out
}

// sessionPresentation computes the sidebar's status and read entry once on
// the server. Aliases are treated the same way the desktop did when it derived
// them locally; an active run outranks a stale stored status, except for
// needs_attention, which the run service writes while a question or permission
// prompt is waiting even though the run is still active.
func sessionPresentation(h types.SessionHeader, active bool) (string, *string) {
	if session.IsSnoozed(h) {
		return "snoozed", nil
	}
	status := "quiet"
	switch {
	case h.Status == "needs_attention" || h.Status == "waiting":
		status = "needs_attention"
	case active || h.Status == "working" || h.Status == "running":
		status = "running"
	case h.Unread:
		status = "unread"
	case h.Status == "done" || h.Status == "completed":
		status = "done"
	}
	action := "mark_unread"
	if h.Unread {
		action = "mark_read"
	} else if h.SettledAt != nil || active || status == "running" {
		return status, nil
	}
	return status, &action
}

func sessionFileChangesToProto(list []types.SessionFileChange) []*consolev1.SessionFileChange {
	out := make([]*consolev1.SessionFileChange, 0, len(list))
	for _, c := range list {
		out = append(out, sessionFileChangeToProto(c))
	}
	return out
}

func fileChangeSummary(changes []types.SessionFileChange) *consolev1.FileChangeSummary {
	paths := make(map[string]struct{}, len(changes))
	out := &consolev1.FileChangeSummary{}
	for _, c := range changes {
		paths[c.Path] = struct{}{}
		out.Additions += uint32(c.Additions)
		out.Deletions += uint32(c.Deletions)
	}
	out.Files = uint32(len(paths))
	return out
}

// sessionListItemToProto is the slim shape used by the list endpoint. The
// full header remains the detail/bootstrap contract.
func sessionListItemToProto(h types.SessionHeader, active bool) *consolev1.SessionListItem {
	rowStatus, readAction := sessionPresentation(h, active)
	out := &consolev1.SessionListItem{
		Id: h.ID, Title: h.Title, Cwd: h.Cwd,
		CreatedAt: h.CreatedAt, UpdatedAt: h.UpdatedAt,
		Status: h.Status, Unread: h.Unread,
		TitlePending: titles.IsGenericTitle(h.Title) && h.MessageCount > 0,
		RowStatus:    rowStatus, ReadAction: readAction,
		Slug:     session.SlugifyTitle(h.Title),
		Provider: h.Provider,
	}
	if h.ProjectID != nil {
		out.ProjectId = h.ProjectID
	}
	if h.DeletedAt != nil {
		out.DeletedAt = h.DeletedAt
	}
	if h.PinnedAt != nil {
		out.PinnedAt = h.PinnedAt
	}
	if h.SettledAt != nil {
		out.SettledAt = h.SettledAt
	}
	if h.SnoozedUntil != nil {
		out.SnoozedUntil = h.SnoozedUntil
	}
	if h.Worktree != nil {
		out.Worktree = &consolev1.SessionWorktree{
			Path: h.Worktree.Path, Branch: h.Worktree.Branch, Repo: h.Worktree.Repo,
		}
	}
	out.Box = sessionBoxToProto(h.Box)
	if launch := services.WorktreeLaunches.Get(h.ID); launch != nil &&
		((h.Worktree == nil && h.Box == nil) || launch.State != services.LaunchProvisioning) {
		state := launch.State
		out.LaunchState = &state
		kind := launch.Kind
		out.LaunchKind = &kind
	}
	return out
}

// sessionHeaderToProto converts a service header to the canonical wire
// type. Timestamps encode as protojson strings; messageCount is always
// populated, preserving the old always-present number.
func sessionHeaderToProto(h types.SessionHeader, active bool) *consolev1.SessionHeader {
	rowStatus, readAction := sessionPresentation(h, active)
	out := &consolev1.SessionHeader{
		Id: h.ID, Title: h.Title, Cwd: h.Cwd,
		ModelId: h.ModelID, Provider: h.Provider, ApprovalMode: h.ApprovalMode,
		CreatedAt: h.CreatedAt, UpdatedAt: h.UpdatedAt,
		MessageCount: func() *int32 { v := int32(h.MessageCount); return &v }(),
		Status:       h.Status,
		TitlePending: titles.IsGenericTitle(h.Title) && h.MessageCount > 0,
		RowStatus:    rowStatus, ReadAction: readAction,
		Slug: session.SlugifyTitle(h.Title),
	}
	if h.ProjectID != nil {
		out.ProjectId = h.ProjectID
	}
	if h.ThinkingLevel != nil {
		out.ThinkingLevel = h.ThinkingLevel
	}
	if h.DeletedAt != nil {
		out.DeletedAt = h.DeletedAt
	}
	if h.PinnedAt != nil {
		out.PinnedAt = h.PinnedAt
	}
	if h.SettledAt != nil {
		out.SettledAt = h.SettledAt
	}
	if h.SnoozedUntil != nil {
		out.SnoozedUntil = h.SnoozedUntil
	}
	out.Unread = h.Unread
	// Provisioning state lives in the in-memory registry, not the session
	// row. A session that already owns its box or worktree is past
	// provisioning regardless of what the registry says, so a crash between
	// attach and clear never leaves a stale "creating…" banner.
	if launch := services.WorktreeLaunches.Get(h.ID); launch != nil &&
		((h.Worktree == nil && h.Box == nil) || launch.State != services.LaunchProvisioning) {
		state := launch.State
		out.LaunchState = &state
		kind := launch.Kind
		out.LaunchKind = &kind
		if launch.Error != "" {
			out.LaunchError = &launch.Error
		}
	}
	if h.Worktree != nil {
		out.Worktree = &consolev1.SessionWorktree{
			Path: h.Worktree.Path, Branch: h.Worktree.Branch, Repo: h.Worktree.Repo,
		}
	}
	out.Box = sessionBoxToProto(h.Box)
	return out
}

// staleRunStatus reports a chat whose indexed status says a run is going but
// whose run is gone, so a read should settle it to done: an abort that skipped
// the terminal status write, or a crash mid-run, would otherwise leave the
// list showing "working" forever.
//
// An unread needs_attention is deliberately left alone. A run that ended in
// an error writes needs_attention on purpose, and settling it here would wipe
// the alert within one list poll, before the user ever saw it. It clears when
// the chat is read (session.MarkRead) or a new run starts.
func staleRunStatus(h types.SessionHeader, active bool) bool {
	if active || session.IsSnoozed(h) {
		return false
	}
	switch h.Status {
	case "working":
		return true
	case "needs_attention":
		return !session.IsUnread(h)
	default:
		return false
	}
}

// sendReadHeader answers a read or unread call with the chat's fresh header,
// so the caller does not need a second request to see the new state.
func sendReadHeader(c fiber.Ctx, sessions *services.SessionService, id string, send func(fiber.Ctx, types.SessionHeader) error) error {
	header, err := sessions.Header(id)
	if err != nil {
		return sessionError(c, fiber.StatusInternalServerError, err.Error())
	}
	if header == nil {
		return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
	}
	return send(c, *header)
}

// RegisterSessionRoutes registers the /api/sessions routes, with the
// response shapes, status codes, and defaults the desktop client expects.
func RegisterSessionRoutes(app *fiber.App, sessions *services.SessionService, runs *run.Service) {
	h := app.Group("/api/sessions")

	// sessionWriter scopes the service to the authenticated device so the
	// events a handler's writes publish carry that device as origin.
	sessionWriter := func(c fiber.Ctx) *services.SessionService {
		return sessions.WithOrigin(deviceOrigin(c))
	}

	// Settling refuses while a run is in flight; the run service owns that
	// state, so the probe arrives as a callback.
	sessions.SetBusyCheck(runs.IsActive)

	// sendSessionHeader emits one header through the canonical wire type.
	sendSessionHeader := func(c fiber.Ctx, header types.SessionHeader) error {
		raw, err := protoMarshal.Marshal(sessionHeaderToProto(header, runs.IsActive(header.ID)))
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	}

	// GET /api/sessions — list, optionally filtered by cwd/projectId/query, with
	// onlyDeleted=true selecting the trash view.
	h.Get("/", func(c fiber.Ctx) error {
		// Read the cursor before the list so a write that lands during the
		// query is replayed by the stream (duplicates dedupe by version);
		// reading it after could skip such a write entirely.
		seq := events.CurrentSeq()
		query := c.Query("query")
		if query == "" {
			query = c.Query("q")
		}
		list, err := sessions.ListFiltered(session.ListFilter{
			Cwd:         c.Query("cwd"),
			ProjectID:   c.Query("projectId"),
			Query:       query,
			OnlyDeleted: c.Query("onlyDeleted") == "true",
		})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		items := make([]*consolev1.SessionListItem, 0, len(list))
		// Settle stale working state on read, mirroring the detail endpoint:
		// without it an abort that skipped the terminal status write (or a
		// crash mid-run) left the home list showing "working" forever.
		for i, header := range list {
			active := runs.IsActive(header.ID)
			if staleRunStatus(header, active) {
				if err := sessionWriter(c).UpdateStatusOnly(header.ID, "done"); err == nil {
					list[i].Status = "done"
					list[i].Unread = session.IsUnread(list[i])
				}
			}
			items = append(items, sessionListItemToProto(list[i], active))
		}
		data, err := marshalProtoList(items)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": data, "seq": seq})
	})

	// POST /api/sessions — create a new session. Defaults: fallback
	// model/provider, cwd, project inference, scratchpad for explicit-null
	// projectId.
	h.Post("/", func(c fiber.Ctx) error {
		var req types.CreateSessionOptions
		if err := json.Unmarshal(c.Body(), &req); err != nil {
			return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
		}
		req.ProjectNull = bodyFieldIsNull(c.Body(), "projectId")
		if req.Box && req.Worktree != nil {
			return sessionError(c, fiber.StatusBadRequest, services.ErrBoxWorktreeConflict.Error())
		}
		if req.Box && !boxsvc.Supported() {
			return sessionError(c, fiber.StatusBadRequest, boxsvc.ErrUnsupported.Error())
		}
		if req.Box && req.Cwd == "" {
			return sessionError(c, fiber.StatusBadRequest, "Box sessions need a source directory.")
		}
		boxSource := req.Cwd
		header, err := sessionWriter(c).Create(req)
		if err != nil {
			// Worktree request errors are client errors, not 500s.
			if errors.Is(err, services.ErrWorktreeScratchpad) ||
				errors.Is(err, services.ErrWorktreeNeedsCwd) ||
				errors.Is(err, session.ErrCwdMissing) ||
				errors.Is(err, gitsvc.ErrNotGitRepo) ||
				errors.Is(err, gitsvc.ErrUnknownBaseBranch) ||
				errors.Is(err, gitsvc.ErrUnbornHEAD) {
				return sessionError(c, fiber.StatusBadRequest, err.Error())
			}
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if req.Box {
			startBoxProvision(runs, header.ID, boxSource, services.LaunchPrompt{})
		}
		return sendSessionHeader(c, header)
	})

	// GET /api/sessions/:id/header — the chat's header alone. Event
	// subscribers use it to adopt a change without reading a transcript.
	h.Get("/:id/header", func(c fiber.Ctx) error {
		header, err := sessions.Header(c.Params("id"))
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if header == nil {
			return sessionError(c, fiber.StatusNotFound, "Session not found.")
		}
		return sendSessionHeader(c, *header)
	})

	// GET /api/sessions/:id — header plus a page of whole transcript turns.
	h.Get("/:id", func(c fiber.Ctx) error {
		id := c.Params("id")
		limit, before, ok := parsePageParams(c)
		if !ok {
			return sessionError(c, fiber.StatusBadRequest, "'limit' and 'before' must be non-negative integers.")
		}
		active := runs.IsActive(id)
		result, err := sessions.LoadTurns(id, limit, before, active)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if result == nil {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		// Settle stale working state on read, mirroring getSession: a chat
		// whose run is gone is done, not stuck working. Status-only — a read
		// must not bump updated_at, which orders the sidebar.
		if staleRunStatus(result.Header, active) {
			if err := sessionWriter(c).UpdateStatusOnly(id, "done"); err == nil {
				result.Header.Status = "done"
				result.Header.Unread = session.IsUnread(result.Header)
			}
		}
		page := &consolev1.SessionMessagesPage{
			Turns:      result.Turns,
			HasMore:    result.HasMore,
			NextCursor: result.NextCursor,
		}
		// The first page refreshes the header; older pages only prepend turns,
		// so sending the same header on every scroll step is pure overhead.
		if before == 0 {
			page.Header = sessionHeaderToProto(result.Header, active)
		}
		if wantsBinary(c) {
			raw, err := proto.Marshal(page)
			if err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			c.Set("Content-Type", protoContentType)
			return c.Send(raw)
		}

		// JSON: proto header on the first page, turns, hasMore flag and cursor.
		var header json.RawMessage
		if page.Header != nil {
			raw, err := protoMarshal.Marshal(page.Header)
			if err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			header = raw
		}
		turnsData, err := marshalProtoList(page.Turns)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{
			"hasMore": result.HasMore, "header": header,
			"turns": turnsData, "nextCursor": result.NextCursor,
		}})
	})

	// GET /api/sessions/:id/images/:ref — an attachment image whose bytes
	// were replaced by a "ref:<sha256>" marker in the transcript page.
	h.Get("/:id/images/:ref", func(c fiber.Ctx) error {
		ref := c.Params("ref")
		if len(ref) != 64 {
			return sessionError(c, fiber.StatusBadRequest, "Invalid image ref.")
		}
		for _, ch := range ref {
			if !(ch >= '0' && ch <= '9' || ch >= 'a' && ch <= 'f') {
				return sessionError(c, fiber.StatusBadRequest, "Invalid image ref.")
			}
		}
		header, err := sessions.Header(c.Params("id"))
		if err != nil || header == nil {
			return sessionError(c, fiber.StatusNotFound, "Session not found.")
		}
		projectID := ""
		if header.ProjectID != nil {
			projectID = *header.ProjectID
		}
		dir := utils.SessionImagesDir(sessions.StorageDir(), projectID, header.ID)
		path := filepath.Join(dir, ref)
		info, err := os.Lstat(path)
		if err != nil || !info.Mode().IsRegular() {
			return sessionError(c, fiber.StatusNotFound, "Image not found.")
		}
		// The ref is the content's sha256, so these bytes never change.
		etag := `"` + ref + `"`
		c.Set("Cache-Control", "private, max-age=31536000, immutable")
		c.Set("ETag", etag)
		if c.Get("If-None-Match") == etag {
			return c.SendStatus(fiber.StatusNotModified)
		}
		return c.SendFile(path)
	})

	// GET /api/sessions/:id/messages/:messageId/results/:callId — the full
	// body of a tool result that history pages leave out.
	h.Get("/:id/messages/:messageId/results/:callId", func(c fiber.Ctx) error {
		// The live stream names a result's message before the tool phase is
		// saved; until then the row is missing, not interrupted.
		if runs.IsActive(c.Params("id")) {
			if saved, err := sessions.HasMessage(c.Params("id"), c.Params("messageId")); err == nil && !saved {
				return sessionError(c, fiber.StatusNotFound, "Tool result is still being saved.")
			}
		}
		res, err := sessions.ToolResult(c.Params("id"), c.Params("messageId"), c.Params("callId"))
		if errors.Is(err, session.ErrToolResultNotFound) {
			return sessionError(c, fiber.StatusNotFound, "Tool result not found.")
		}
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if wantsBinary(c) {
			raw, err := proto.Marshal(res)
			if err != nil {
				return sessionError(c, fiber.StatusInternalServerError, "encode failed")
			}
			c.Set("Content-Type", protoContentType)
			return c.Send(raw)
		}
		raw, err := protoMarshal.Marshal(res)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// PATCH /api/sessions/:id — update title, model/provider, approval mode,
	// or cwd/project (the latter only before the first message).
	// Returns the refreshed header.
	h.Patch("/:id", func(c fiber.Ctx) error {
		id := c.Params("id")
		var req struct {
			Title         *string `json:"title"`
			ModelID       *string `json:"modelId"`
			Provider      *string `json:"provider"`
			ApprovalMode  *string `json:"approvalMode"`
			ThinkingLevel *string `json:"thinkingLevel"`
			Cwd           *string `json:"cwd"`
			Pinned        *bool   `json:"pinned"`
		}
		if err := json.Unmarshal(c.Body(), &req); err != nil {
			return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
		}
		present := bodyFieldsPresent(c.Body(), "projectId", "cwd")

		header, err := sessions.Header(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if header == nil {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		if header.Box != nil && (present["cwd"] || present["projectId"]) {
			return sessionError(c, fiber.StatusBadRequest, "A box session's working directory stays in its box.")
		}

		if req.Title != nil && *req.Title != "" {
			if err := sessionWriter(c).UpdateTitle(id, *req.Title); err != nil {
				return sessionError(c, fiber.StatusInternalServerError, err.Error())
			}
		}
		if present["cwd"] || present["projectId"] {
			// Cwd lock: silently ignore project/cwd moves once the chat has
			// messages (a no-op update, which keeps the client's
			// header refresh running).
			if header.MessageCount == 0 {
				cwd := header.Cwd
				if req.Cwd != nil {
					cwd = *req.Cwd
				}
				var projectID *string
				projectGiven := present["projectId"]
				if present["projectId"] {
					// Explicit value (or null) passes through as-is;
					// null/"scratch" become scratch in UpdateCwd.
					projectID = parseNullableString(c.Body(), "projectId")
					// Clearing to No project without a cwd (mobile): point at
					// the session's sandboxed scratch dir.
					if (projectID == nil || *projectID == "" || *projectID == "scratch") && req.Cwd == nil {
						cwd = filepath.Join(utils.ConsoleStorageDir(), "scratch", id)
					}
				} else if cwd != "" {
					// Key absent: infer the project from cwd.
					// No match means no project.
					if found, err := sessions.ProjectByDir(cwd); err == nil && found != "" {
						projectID = &found
					}
					projectGiven = true
				} else {
					projectID = header.ProjectID
				}
				if err := sessionWriter(c).UpdateCwd(id, cwd, projectID, projectGiven); err != nil {
					// A ghost folder is a client fixable state, not a
					// server fault: the project's directory was deleted.
					if errors.Is(err, session.ErrCwdMissing) {
						return sessionError(c, fiber.StatusBadRequest, err.Error())
					}
					return sessionError(c, fiber.StatusInternalServerError, err.Error())
				}
			}
		}
		if req.ModelID != nil && *req.ModelID != "" {
			provider := ""
			if req.Provider != nil {
				provider = *req.Provider
			}
			if provider == "" {
				provider = header.Provider
			}
			if provider == "" {
				provider = session.DefaultFallbackProvider
			}
			if err := sessionWriter(c).UpdateModel(id, *req.ModelID, provider); err != nil {
				return sessionError(c, fiber.StatusInternalServerError, err.Error())
			}
		}
		if req.ApprovalMode != nil && *req.ApprovalMode != "" {
			if err := sessionWriter(c).UpdateApprovalMode(id, *req.ApprovalMode); err != nil {
				return sessionError(c, fiber.StatusInternalServerError, err.Error())
			}
			if runs != nil {
				runs.Broadcast(id, loop.Event{
					Kind:         loop.EventSessionApprovalModeUpdated,
					ApprovalMode: *req.ApprovalMode,
				})
			}
		}
		if req.ThinkingLevel != nil && *req.ThinkingLevel != "" {
			if err := sessionWriter(c).UpdateThinkingLevel(id, *req.ThinkingLevel); err != nil {
				return sessionError(c, fiber.StatusInternalServerError, err.Error())
			}
		}
		if req.Pinned != nil {
			if err := sessionWriter(c).SetPinned(id, *req.Pinned); err != nil {
				return sessionError(c, fiber.StatusInternalServerError, err.Error())
			}
		}

		updated, err := sessions.Header(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if updated == nil {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		return sendSessionHeader(c, *updated)
	})

	// POST /api/sessions/:id/worktree — convert an existing, message-less
	// session in place into a worktree session (branch off its current cwd,
	// re-point cwd at the new worktree). Never creates a new session row —
	// distinct from POST /api/sessions with a worktree spec, which always
	// mints a fresh session.
	h.Post("/:id/worktree", func(c fiber.Ctx) error {
		id := c.Params("id")
		var spec types.CreateWorktreeSpec
		if len(c.Body()) > 0 {
			if err := json.Unmarshal(c.Body(), &spec); err != nil {
				return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
			}
		}
		header, err := sessionWriter(c).AttachWorktree(id, &spec)
		if err != nil {
			switch {
			case errors.Is(err, services.ErrSessionNotFound):
				return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
			case errors.Is(err, services.ErrWorktreeSessionHasMessages),
				errors.Is(err, services.ErrWorktreeAlreadyOwned),
				errors.Is(err, services.ErrWorktreeScratchpad),
				errors.Is(err, services.ErrWorktreeNeedsCwd),
				errors.Is(err, gitsvc.ErrNotGitRepo),
				errors.Is(err, gitsvc.ErrUnbornHEAD):
				return sessionError(c, fiber.StatusBadRequest, err.Error())
			default:
				return sessionError(c, fiber.StatusInternalServerError, err.Error())
			}
		}
		return sendSessionHeader(c, header)
	})

	// POST /api/sessions/:id/fork — duplicate history through messageId
	// (inclusive) into a new idle session sharing cwd/worktree.
	h.Post("/:id/fork", func(c fiber.Ctx) error {
		id := c.Params("id")
		var body struct {
			MessageID string `json:"messageId"`
		}
		if len(c.Body()) > 0 {
			if err := json.Unmarshal(c.Body(), &body); err != nil {
				return sessionError(c, fiber.StatusBadRequest, "Invalid request body.")
			}
		}
		if body.MessageID == "" {
			return sessionError(c, fiber.StatusBadRequest, "messageId is required")
		}
		if runs.IsActive(id) {
			return sessionError(c, fiber.StatusConflict, "Session has an active run.")
		}
		header, err := sessionWriter(c).Fork(id, body.MessageID)
		if err != nil {
			switch {
			case errors.Is(err, session.ErrForkSessionNotFound):
				return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
			case errors.Is(err, session.ErrForkMessageNotFound):
				return sessionError(c, fiber.StatusNotFound, "Message not found.")
			default:
				return sessionError(c, fiber.StatusInternalServerError, err.Error())
			}
		}
		return sendSessionHeader(c, header)
	})

	// DELETE /api/sessions/:id — soft delete.
	h.Delete("/:id", func(c fiber.Ctx) error {
		id := c.Params("id")
		deleted, err := sessionWriter(c).SoftDelete(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if !deleted {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		// Clients (including ones not looking at this chat) close the chat's
		// browser tabs and drop its kernel state on this signal.
		runs.NotifySessionDeleted(id)
		raw, err := protoMarshal.Marshal(&consolev1.SessionDeleteResponse{Id: id, Deleted: true})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// POST /api/sessions/:id/restore — restore a soft-deleted session.
	h.Post("/:id/restore", func(c fiber.Ctx) error {
		id := c.Params("id")
		restored, err := sessionWriter(c).Restore(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if !restored {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		raw, err := protoMarshal.Marshal(&consolev1.SessionRestoreResponse{Id: id, Restored: true})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// POST /api/sessions/:id/settle — mark a finished chat settled. Refused
	// with 409 while a run is in flight or a prompt is queued.
	h.Post("/:id/settle", func(c fiber.Ctx) error {
		id := c.Params("id")
		settled, err := sessionWriter(c).Settle(id)
		if errors.Is(err, session.ErrSessionBusy) {
			return sessionError(c, fiber.StatusConflict, "Finish or stop the run before settling this chat.")
		}
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if !settled {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		// Tabs persist between runs; settling ends their lifecycle.
		// Closing them can take seconds, which the reply must not wait for.
		go func() {
			defer crashreport.Recover()
			runs.NotifySessionSettled(id)
		}()
		raw, err := protoMarshal.Marshal(&consolev1.SessionSettleResponse{Id: id, Settled: true})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// POST /api/sessions/:id/snooze — park a chat until the given
	// epoch-millis deadline. Works on a running chat too (the run continues,
	// quietly); refused with 409 for a settled chat.
	h.Post("/:id/snooze", func(c fiber.Ctx) error {
		id := c.Params("id")
		var body struct {
			Until int64 `json:"until"`
		}
		if err := json.Unmarshal(c.Body(), &body); err != nil || body.Until == 0 {
			return sessionError(c, fiber.StatusBadRequest, "Snooze needs a future time.")
		}
		snoozed, err := sessionWriter(c).Snooze(id, body.Until)
		if errors.Is(err, session.ErrSessionSettled) {
			return sessionError(c, fiber.StatusConflict, "Move this chat back to active before snoozing it.")
		}
		if errors.Is(err, session.ErrSnoozeInPast) {
			return sessionError(c, fiber.StatusBadRequest, "Snooze time must be in the future.")
		}
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if !snoozed {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		until := body.Until
		raw, err := protoMarshal.Marshal(&consolev1.SessionSnoozeResponse{Id: id, Snoozed: true, SnoozedUntil: &until})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// POST /api/sessions/:id/unsnooze — bring a snoozed chat back now.
	h.Post("/:id/unsnooze", func(c fiber.Ctx) error {
		id := c.Params("id")
		unsnoozed, err := sessionWriter(c).Unsnooze(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if !unsnoozed {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		raw, err := protoMarshal.Marshal(&consolev1.SessionSnoozeResponse{Id: id, Snoozed: false})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// POST /api/sessions/:id/unsettle — bring a settled chat back to active.
	h.Post("/:id/unsettle", func(c fiber.Ctx) error {
		id := c.Params("id")
		unsettled, err := sessionWriter(c).Unsettle(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if !unsettled {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		raw, err := protoMarshal.Marshal(&consolev1.SessionSettleResponse{Id: id, Settled: false})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// POST /api/sessions/:id/read — a client showed this chat. Idempotent.
	// Also clears a lingering needs_attention with no run behind it.
	h.Post("/:id/read", func(c fiber.Ctx) error {
		id := c.Params("id")
		known, err := sessionWriter(c).MarkRead(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if !known {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		runs.NotifyReadState(id)
		return sendReadHeader(c, sessions, id, sendSessionHeader)
	})

	// POST /api/sessions/:id/unread — make a read chat unread again. Refused
	// with 409 while a run is in flight or for a settled chat.
	h.Post("/:id/unread", func(c fiber.Ctx) error {
		id := c.Params("id")
		known, err := sessionWriter(c).MarkUnread(id)
		if errors.Is(err, session.ErrSessionBusy) {
			return sessionError(c, fiber.StatusConflict, "This chat is running; it will be unread when it finishes.")
		}
		if errors.Is(err, session.ErrSessionSettled) {
			return sessionError(c, fiber.StatusConflict, "Move this chat back to active before marking it unread.")
		}
		if errors.Is(err, session.ErrSessionSnoozed) {
			return sessionError(c, fiber.StatusConflict, "This chat is snoozed; it will be unread when the snooze ends.")
		}
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if !known {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		runs.NotifyReadState(id)
		return sendReadHeader(c, sessions, id, sendSessionHeader)
	})

	// DELETE /api/sessions/:id/permanent — irreversibly delete a
	// soft-deleted session. Any owned worktree is force-removed (dirty
	// worktrees and unmerged branches included).
	h.Delete("/:id/permanent", func(c fiber.Ctx) error {
		id := c.Params("id")
		deleted, err := sessionWriter(c).PermanentDelete(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if !deleted {
			return sessionError(c, fiber.StatusNotFound, "Deleted session '"+id+"' not found.")
		}
		runs.NotifySessionDeleted(id)
		raw, err := protoMarshal.Marshal(&consolev1.SessionPermanentDeleteResponse{Id: id, PermanentlyDeleted: true})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// POST /api/sessions/trash/restore-all and /trash/delete-all — one request
	// for every chat the client listed, so leaving the trash page cannot stop
	// it halfway. The ids are the ones the user confirmed: a chat deleted
	// elsewhere in the meantime is left alone. Each chat reports its own
	// session event as it goes, with no origin, because the device that asked
	// follows along through those events too.
	h.Post("/trash/restore-all", func(c fiber.Ctx) error {
		return trashAll(c, "restored", sessions.Restore)
	})
	h.Post("/trash/delete-all", func(c fiber.Ctx) error {
		return trashAll(c, "deleted", func(id string) (bool, error) {
			deleted, err := sessions.PermanentDelete(id)
			if deleted {
				runs.NotifySessionDeleted(id)
			}
			return deleted, err
		})
	})

	// GET /api/sessions/:id/subagents — live (running) subagents.
	h.Get("/:id/subagents", func(c fiber.Ctx) error {
		subagents, err := sessions.GetSubagents(c.Params("id"))
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		items := make([]*consolev1.SubagentInfo, 0, len(subagents))
		for _, sub := range subagents {
			items = append(items, subagentToProto(sub))
		}
		data, err := marshalProtoList(items)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": data})
	})

	// GET /api/sessions/:id/suggestions — the latest follow-up prompts, kept
	// until the next run starts. Empty when there are none.
	h.Get("/:id/suggestions", func(c fiber.Ctx) error {
		items, err := sessions.GetSessionSuggestions(c.Params("id"))
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		return c.JSON(fiber.Map{"success": true, "data": items})
	})

	// GET /api/sessions/:id/prompts — every user prompt (id, time, one-line
	// preview), oldest first, for "jump to prompt" lists. Ids match the loaded
	// messages', so a client can find the row or page older history to it.
	h.Get("/:id/prompts", func(c fiber.Ctx) error {
		id := c.Params("id")
		prompts, err := sessions.ListPrompts(id)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if prompts == nil {
			return sessionError(c, fiber.StatusNotFound, "Session '"+id+"' not found.")
		}
		return c.JSON(fiber.Map{"success": true, "data": prompts})
	})

	// GET /api/sessions/:id/changes — session file changes with optional turn filter.
	// Rows are metadata only; one file's diff comes from /changes/diff.
	h.Get("/:id/changes", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		turnIndex := -1 // -1 means all turns
		if turnStr := c.Query("turnIndex"); turnStr != "" {
			turnIndex = fiber.Query[int](c, "turnIndex", 0)
		}
		var changes []types.SessionFileChange
		var err error
		changes, err = sessions.GetSessionFileChangesWithoutDiff(sessionID, turnIndex)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		rows := sessionFileChangesToProto(changes)
		data, err := marshalProtoList(rows)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": data})
	})

	// GET /api/sessions/:id/changes/summary — totals over the same rows as
	// /changes, with the same optional turnIndex filter.
	h.Get("/:id/changes/summary", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		turnIndex := -1
		if turnStr := c.Query("turnIndex"); turnStr != "" {
			turnIndex = fiber.Query[int](c, "turnIndex", 0)
		}
		summary, err := sessions.GetFileChangeSummary(sessionID, turnIndex)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		raw, err := protoMarshal.Marshal(&consolev1.FileChangeSummary{
			Files:     uint32(summary.Files),
			Additions: uint32(summary.Additions),
			Deletions: uint32(summary.Deletions),
		})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	// GET /api/sessions/:id/changes/diff — raw diff text for a specific file change.
	h.Get("/:id/changes/diff", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		path := c.Query("path")
		if path == "" {
			return sessionError(c, fiber.StatusBadRequest, "path query parameter is required")
		}
		turnIndex := -1
		if turnStr := c.Query("turnIndex"); turnStr != "" {
			turnIndex = fiber.Query[int](c, "turnIndex", 0)
		}
		diffText, err := sessions.GetFileChangeDiff(sessionID, path, turnIndex)
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		if diffText == nil {
			return sessionError(c, fiber.StatusNotFound, "file change not found")
		}
		raw, err := protoMarshal.Marshal(&consolev1.SessionFileChangeDiff{ParsedDiff: diffsvc.DiffText(*diffText)})
		if err != nil {
			return sessionError(c, fiber.StatusInternalServerError, "encode failed")
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})
	// POST /api/sessions/:id/changes/reviewed — mark/unmark a file change as reviewed.
	h.Post("/:id/changes/reviewed", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		var body struct {
			Path      string `json:"path"`
			TurnIndex int    `json:"turnIndex"`
			Reviewed  bool   `json:"reviewed"`
		}
		if err := c.Bind().Body(&body); err != nil {
			return sessionError(c, fiber.StatusBadRequest, "invalid request body")
		}
		if body.Path == "" {
			return sessionError(c, fiber.StatusBadRequest, "path is required")
		}
		if err := sessions.SetFileChangeReviewed(sessionID, body.Path, body.TurnIndex, body.Reviewed); err != nil {
			return sessionError(c, fiber.StatusInternalServerError, err.Error())
		}
		return c.SendStatus(fiber.StatusNoContent)
	})
}

// sessionError writes the {success: false, error} response with the given
// status code.
func sessionError(c fiber.Ctx, code int, message string) error {
	return c.Status(code).JSON(fiber.Map{"success": false, "error": message})
}

// parsePageParams reads get-session pagination in turns: default limit 20,
// limit non-negative (0 returns every turn), before positive when present.
func parsePageParams(c fiber.Ctx) (limit, before int64, ok bool) {
	limit = 20
	if raw := c.Query("limit"); raw != "" {
		v, err := strconv.Atoi(raw)
		if err != nil || v < 0 {
			return 0, 0, false
		}
		limit = int64(v)
	}
	if raw := c.Query("before"); raw != "" {
		v, err := strconv.Atoi(raw)
		if err != nil || v < 1 {
			return 0, 0, false
		}
		before = int64(v)
	}
	return limit, before, true
}

// bodyFieldsPresent reports which of the named top-level JSON keys are
// present in a request body (used to tell omitted apart from explicit null).
func bodyFieldsPresent(body []byte, keys ...string) map[string]bool {
	var raw map[string]json.RawMessage
	present := make(map[string]bool, len(keys))
	if err := json.Unmarshal(body, &raw); err != nil {
		return present
	}
	for _, k := range keys {
		_, present[k] = raw[k]
	}
	return present
}

// bodyFieldIsNull reports whether a top-level JSON key is present with an
// explicit null value.
func bodyFieldIsNull(body []byte, key string) bool {
	var raw map[string]json.RawMessage
	if err := json.Unmarshal(body, &raw); err != nil {
		return false
	}
	v, ok := raw[key]
	return ok && string(v) == "null"
}

// parseNullableString reads a top-level JSON string key: nil for explicit
// null (or when unparseable), matching the nullable string DTO fields.
func parseNullableString(body []byte, key string) *string {
	var raw map[string]json.RawMessage
	if err := json.Unmarshal(body, &raw); err != nil {
		return nil
	}
	v, ok := raw[key]
	if !ok || string(v) == "null" {
		return nil
	}
	var s string
	if err := json.Unmarshal(v, &s); err != nil {
		return nil
	}
	return &s
}

// trashAll applies one trash action to every listed chat, carrying on past a
// chat that fails. An id that is already gone counts as handled.
func trashAll(c fiber.Ctx, done string, apply func(id string) (bool, error)) error {
	var body struct {
		IDs []string `json:"ids"`
	}
	if err := json.Unmarshal(c.Body(), &body); err != nil || len(body.IDs) == 0 {
		return sessionError(c, fiber.StatusBadRequest, "Field 'ids' is required.")
	}
	return runOrStart(c, "trash", "", func(report jobs.Report) jobs.Outcome {
		var firstErr error
		failed := 0
		for i, id := range body.IDs {
			if _, err := apply(id); err != nil {
				failed++
				if firstErr == nil {
					firstErr = err
				}
			}
			report((i+1)*100/len(body.IDs), "")
		}
		if failed > 0 {
			return jobFailed(fiber.StatusInternalServerError,
				fmt.Errorf("%d of %d chats could not be %s: %w", failed, len(body.IDs), done, firstErr))
		}
		return jobOK(fiber.Map{"count": len(body.IDs)})
	})
}
