// Per-turn drive: chain turns with staged-prompt drain (execute/nextTurn),
// build one agent per prompt (runOneTurn), and swap DefaultTools entries
// for per-run bound instances (replaceTool).
package run

import (
	"context"
	"errors"
	"fmt"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"slices"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/codemode"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/roles"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/systemprompt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/titles"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/mcp"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
	"github.com/MoeForge/moego/base64"
)

// setStatus persists the indexed session status that session lists and the
// mobile home badge read back. Best-effort: a status write must never fail a
// run, and a stale value is repaired by the settle-on-read path in
// routes/sessions.go when the run is no longer active.
func (s *Service) setStatus(sessionID, status string) {
	if s.sessions == nil {
		return
	}
	if err := s.sessions.UpdateStatus(sessionID, status); err != nil {
		slog.Warn("run: session status update failed", "session", sessionID, "status", status, "error", err)
	}
}

// finishRun settles the status and marks the chat unread in one write.
// Best-effort like setStatus: it must never fail a run.
func (s *Service) finishRun(sessionID, status string) {
	if s.sessions == nil {
		return
	}
	if err := s.sessions.FinishRun(sessionID, status); err != nil {
		slog.Warn("run: finish run failed", "session", sessionID, "status", status, "error", err)
	}
}

// execute drives one turn per loop iteration, draining a staged prompt as
// the next turn when the previous settled cleanly. A failed turn holds
// (not auto-runs, not drops) any staged prompt. One hub spans the whole
// chain so subscribers keep gap-free sequence numbers.
func (s *Service) execute(ctx context.Context, sessionID, runID string, first Prompt, firstProvider loop.Provider, firstProviderID string, hub *Hub, done chan struct{}) {
	defer close(done)
	defer func() {
		// Browser tabs opened by this run's browser kernel are run-scoped:
		// close them here instead of relying on the model to remember. The
		// handler bound to this run is the one that can reach its tabs.
		if s.browseruseManager != nil && s.browserManager != nil {
			ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
			s.browseruseManager.CloseOwnedTabs(ctx, sessionID, s.browserManager.HandlerFor(sessionID))
			cancel()
		}
		// Pre-write snapshots are only meaningful for the run that captured
		// them; release them with the run so the map cannot grow unbounded
		// across a long-lived server.
		s.snapshots.drop(sessionID)
		// Backstop for the paths that never reach the terminal branch: the
		// slot is normally released before the hub closes, so that a run
		// which has observably finished frees the session for the next one.
		if s.releaseSlot(sessionID, hub) {
			s.decisions.RejectAllForSession(sessionID, "Run ended")
		}
	}()

	current, currentCtx := first, ctx
	currentProvider, currentProviderID := firstProvider, firstProviderID
	// Per-run account pins: the provider's active account is resolved once
	// per run and stays pinned even if the user switches (decision 7).
	pins := &accountPins{}
	// Mark working once per run, not per turn: a drained staged prompt keeps
	// the same run (and therefore the same status) across its turns.
	s.setStatus(sessionID, "working")
	runStartedAt := time.Now()
	hub.Broadcast(loop.Event{Kind: loop.EventSessionStart, StartedAt: runStartedAt})
	var runErr error
	for {
		turnErr := s.runOneTurn(currentCtx, sessionID, runID, current, hub, &currentProvider, &currentProviderID, pins)
		runErr = turnErr
		if turnErr != nil && !errors.Is(turnErr, context.Canceled) {
			slog.Warn("run turn error", "session", sessionID, "error", turnErr)
			s.persistRunError(sessionID, turnErr)
		}
		next, hasNext := s.nextTurn(currentCtx, turnErr, sessionID, hub)
		if !hasNext {
			// Terminal frame: sessionEnd always closes the wire stream, on
			// done and on abort alike.
			aborted := currentCtx.Err() != nil
			if aborted {
				// Abort/steer is a user action, not a failure: settle done
				// never needs_attention.
				s.setStatus(sessionID, "done")
			} else if runErr == nil {
				s.finishRun(sessionID, "done")
			} else {
				s.finishRun(sessionID, "needs_attention")
			}
			// Release the session before the hub closes: a run that has
			// observably finished must leave the session free, or a client
			// that starts the next run the moment this one ends is told the
			// session is busy. The status is written first, and this run's
			// pending decisions are cleared before a new run can install its
			// own, so neither can be clobbered by the other.
			// Release the session before the hub closes: a run that has
			// observably finished must leave the session free, or a client
			// that starts the next run the moment this one ends is told the
			// session is busy. The status is written first, and this run's
			// pending decisions are cleared before a new run can install its
			// own, so neither can be clobbered by the other.
			if s.releaseSlot(sessionID, hub) {
				s.decisions.RejectAllForSession(sessionID, "Run ended")
			}
			hub.Broadcast(loop.Event{Kind: loop.EventSessionEnd})
			if aborted {
				hub.Close(OutcomeAborted)
				// Stop ends this run, not the queue: each staged prompt starts
				// as its own run, oldest first. Draining them here as turns of
				// this run would hold the active slot and reject the next send.
				if _, err := s.startStagedIfIdle(sessionID); err != nil {
					slog.Warn("start prompt queued during settle", "session", sessionID, "error", err)
				}
			} else {
				hub.Close(OutcomeDone)
				if runErr == nil {
					s.notifyDone(sessionID)
					// A prompt queued after nextTurn looked but before the slot was
					// released would never be drained: nothing is running to drain it.
					started, err := s.startStagedIfIdle(sessionID)
					if err != nil {
						slog.Warn("start prompt queued during settle", "session", sessionID, "error", err)
					}
					if !started {
						s.startSuggestions(sessionID, currentProviderID, suggestionModelID(s, sessionID, current), pins)
					}
				}
			}
			return
		}
		nextCtx, nextCancel := context.WithCancelCause(context.Background())
		s.mu.Lock()
		if ar, ok := s.active[sessionID]; ok && ar.hub == hub {
			ar.cancel = nextCancel
		} else {
			nextCancel(errRunAborted)
		}
		s.mu.Unlock()
		current, currentCtx = next, nextCtx
	}
}

// persistRunError writes a terminal failure as an assistant message so it
// survives reloads and appears on every client. Aborts are user actions rather
// than failures; context.Canceled also covers a steer into a staged prompt.
func (s *Service) persistRunError(sessionID string, err error) {
	if s.sessions == nil || errors.Is(err, context.Canceled) {
		return
	}
	text := strings.TrimSpace(err.Error())
	if text == "" {
		return
	}
	msg := loop.AssistantMessage{
		ID:         "msg_" + randomHex(16),
		Role:       loop.RoleAssistant,
		StopReason: loop.StopError,
		Content:    []any{loop.TextPart{Type: "text", Text: text}},
	}
	raw, marshalErr := loop.ToProtoBytes(msg)
	if marshalErr != nil {
		slog.Warn("run: encode error message failed", "session", sessionID, "error", marshalErr)
		return
	}
	if appendErr := s.sessions.AppendMessage(sessionID, types.AgentMessage{
		ID:   msg.ID,
		Role: string(loop.RoleAssistant),
		Data: raw,
	}); appendErr != nil {
		slog.Warn("run: persist error message failed", "session", sessionID, "error", appendErr)
	}
}

// normalizePromptAttachments narrows client image formats to the four types
// accepted by the model providers. It sniffs the bytes so a wrong MIME label
// cannot smuggle an unsupported payload upstream; BMP/TIFF are re-encoded,
// while formats without a standard decoder are rejected before any HTTP call.
func normalizePromptAttachments(items []Attachment) ([]Attachment, error) {
	out := make([]Attachment, 0, len(items))
	for i, item := range items {
		raw, err := base64.StdEncoding.DecodeString(item.Data)
		if err != nil || len(raw) == 0 {
			return nil, fmt.Errorf("attachment %d is not valid base64 image data", i+1)
		}
		mime := imageutil.SniffMime(raw)
		label := strings.TrimSpace(strings.ToLower(item.MimeType))
		if mime == "" {
			switch label {
			case "image/bmp", "image/x-ms-bmp", "image/tiff":
				mime = label
			case "image/jpg":
				mime = "image/jpeg"
			default:
				return nil, fmt.Errorf("attachment %d has unsupported MIME type %q", i+1, item.MimeType)
			}
		}
		if normalized := imageutil.NormalizeProviderMime(mime); normalized != "" {
			out = append(out, Attachment{Data: item.Data, MimeType: normalized})
			continue
		}
		payload, err := imageutil.Fit(raw, mime)
		if err != nil || payload.Mime == "" {
			return nil, fmt.Errorf("attachment %d has format %q that cannot be converted", i+1, item.MimeType)
		}
		out = append(out, Attachment{
			Data:     base64.StdEncoding.EncodeToString(payload.Data),
			MimeType: imageutil.NormalizeProviderMime(payload.Mime),
		})
	}
	return out, nil
}

// nextTurn decides whether a staged prompt drains as the next turn. A clean
// settle always drains; a steer cancel drains the staged prompt (halt now,
// it runs next on the same run). An abort-cancel settle must NOT drain:
// the queue survives Stop and each prompt starts as its own run via
// startStagedIfIdle, so draining here would keep this run's slot held and
// reject the user's next send with ErrActive.
func (s *Service) nextTurn(ctx context.Context, turnErr error, sessionID string, hub *Hub) (Prompt, bool) {
	if turnErr != nil && !errors.Is(turnErr, context.Canceled) {
		return Prompt{}, false
	}
	if ctx.Err() != nil && context.Cause(ctx) != errRunSteered {
		return Prompt{}, false
	}
	staged, ok := s.takeStaged(sessionID)
	if !ok {
		// Work that finished while this run was settling would otherwise be
		// stranded: the listener saw an active run and skipped the wake.
		if turnErr == nil && ctx.Err() == nil {
			if work := s.BackgroundWorkManager(); work != nil && work.HasUndelivered(sessionID) {
				return Prompt{Synthetic: true}, true
			}
		}
		return Prompt{}, false
	}
	s.broadcastQueue(sessionID, true)
	return staged, true
}

// countUserMessages returns how many user messages a decoded history holds,
// which is the zero-based index of the next turn.
func countUserMessages(history []any) int {
	n := 0
	for _, msg := range history {
		if user, ok := msg.(loop.UserMessage); ok && !user.Synthetic {
			n++
		}
	}
	return n
}

// writePaths returns the files a tool call is about to modify. Each gets a
// baseline snapshot on its first touch in the turn so the recorded change
// is the net effect of the whole turn; read-only tools touch nothing.
//
// Unparseable or empty argument payloads yield no paths, which simply means
// the later recording step falls back to argument-only information.
func writePaths(call tools.ToolCall) []string {
	switch tools.CanonicalName(call.Name) {
	case "writeFile", "batchWrite", "editFile":
	default:
		return nil
	}
	if len(call.Arguments) == 0 {
		return nil
	}
	// Both tools describe their targets the same way: a "path" for
	// write_file, or "files"[].path for batchWrite. Read both shapes so one
	// unmarshal serves either tool.
	var in struct {
		Path       string `json:"path"`
		TargetFile string `json:"targetFile"`
		Files      []struct {
			Path string `json:"path"`
		} `json:"files"`
	}
	if err := json.Unmarshal(call.Arguments, &in); err != nil {
		return nil
	}
	var paths []string
	if in.Path != "" {
		paths = append(paths, in.Path)
	} else if in.TargetFile != "" {
		paths = append(paths, in.TargetFile)
	}
	for _, f := range in.Files {
		if f.Path != "" {
			paths = append(paths, f.Path)
		}
	}
	return paths
}

// replaceTool swaps a DefaultTools entry for a per-run bound instance
// (simulated subagent → loop-bound real one). Appends when absent.
func replaceTool(list []tools.Tool, name string, replacement tools.Tool) []tools.Tool {
	out := make([]tools.Tool, 0, len(list))
	replaced := false
	for _, t := range list {
		if t.Name() == name {
			if !replaced {
				out = append(out, replacement)
				replaced = true
			}
			continue
		}
		out = append(out, t)
	}
	if !replaced {
		out = append(out, replacement)
	}
	return out
}

// withoutTool filters one named tool from a list. Used for tools a nested
// subagent must not inherit even when the parent run has activated them.
func withoutTool(list []tools.Tool, name string) []tools.Tool {
	out := make([]tools.Tool, 0, len(list))
	for _, t := range list {
		if t.Name() != name {
			out = append(out, t)
		}
	}
	return out
}

// runOneTurn builds the agent for one prompt and pumps its events to the
// hub, returning the terminal error (nil on success). The provider instance
// is reused unless the prompt switches provider id.
func (s *Service) runOneTurn(ctx context.Context, sessionID, runID string, dto Prompt, hub *Hub, current *loop.Provider, currentID *string, pins *accountPins) error {
	header, err := s.sessions.Header(sessionID)
	if err != nil {
		hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
		return err
	}
	if header == nil {
		err := ErrNoSession
		hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
		return err
	}

	// A synthetic turn is the server waking an idle session for finished
	// background work. The claimed results become the (hidden) user message;
	// if another turn already took them there is nothing to do.
	if dto.Synthetic {
		text, items, ok := s.wakeContext(sessionID)
		if !ok {
			return nil
		}
		dto.Text, dto.woken = text, items
	}

	// A typed /command (/computer-use) switches its
	// capability on for the session. The message itself is never rewritten:
	// what the user typed is what gets persisted and displayed, and the
	// reference travels in setup (sent every turn, never saved).
	s.activateInvoked(sessionID, dto.Text)

	providerID := dto.Provider
	if providerID == "" {
		providerID = header.Provider
	}
	modelID := dto.ModelID
	if modelID == "" {
		modelID = header.ModelID
	}
	headerMode := permissions.Normalize(header.ApprovalMode)
	approval := dto.ApprovalMode
	if approval == "" {
		approval = header.ApprovalMode
	}
	mode := permissions.Normalize(approval)
	// Stale-mode guard: if the session has already been upgraded to full-access,
	// do not let a prompt payload carrying a stale plan-mode demote it.
	// Intentional mode changes update the session header directly via PATCH /sessions/:id.
	if headerMode == permissions.FullAccess && mode == permissions.PlanMode {
		mode = permissions.FullAccess
	}

	if providerID != *currentID {
		switched, err := s.Lookup(providerID)
		if err != nil {
			hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
			return err
		}
		*current = switched
		*currentID = providerID
	}
	provider := *current

	// Resolve the run model (catalog hit or synthetic fallback) for
	// thinking validation and the vision fallback below.
	model := s.resolveModel(ctx, providerID, modelID)
	effectiveThinking := dto.Thinking
	// A session can carry a stale level after switching providers, so
	// providers without a thinking-level vocabulary discard it instead of
	// failing the run. OpenCode models are cataloged without levels unless
	// their family has a known effort vocabulary; Devin models are the same
	// — only collapsed effort families declare levels. Models that do
	// declare levels fall through to normal validation.
	if (model.Provider == "opencode" || model.Provider == "devin") && len(model.ThinkingLevels) == 0 {
		effectiveThinking = ""
	} else if effectiveThinking == "" {
		effectiveThinking = model.DefaultThinking
		if effectiveThinking != "" && (header.ThinkingLevel == nil || *header.ThinkingLevel != effectiveThinking) {
			_ = s.sessions.UpdateThinkingLevel(sessionID, effectiveThinking)
		}
	}
	var wakeLabel string
	if dto.Synthetic {
		wakeLabel = wakeMessage(dto.woken)
	}
	attachments, err := normalizePromptAttachments(dto.Attachments)
	if err != nil {
		err = fmt.Errorf("Unsupported image format: %w", err)
		hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
		return err
	}
	user := loop.UserMessage{
		Role:         loop.RoleUser,
		Content:      dto.Text,
		ContextFiles: dto.ContextFiles,
		Annotations:  dto.Annotations,
		Synthetic:    dto.Synthetic,
		Source:       dto.Source,
		ApprovalMode: string(mode),
		WakeLabel:    wakeLabel,
	}
	for _, a := range attachments {
		user.Attachments = append(user.Attachments, loop.ImageAttachment{Data: a.Data, MimeType: a.MimeType})
	}

	// Image attachments on a model without image support fall back to the
	// configured vision role model — the whole turn runs on it. The swap is
	// all-or-nothing: when the vision provider has no usable credential the
	// run stays on the original model and loop.Agent.StripImages omits the
	// image parts from provider-bound history (persisted history keeps them).
	visionSwapped := false
	if len(dto.Attachments) > 0 && !model.SupportsImages {
		if vision, ok := s.resolveVision(model); ok {
			if switched, err := s.Lookup(vision.Provider); err == nil {
				model = vision
				modelID, providerID = vision.ID, vision.Provider
				provider = switched
				*current, *currentID = switched, providerID
				visionSwapped = true
			}
		}
	}
	stripImages := !model.SupportsImages

	// Thinking levels are model-specific: after a vision takeover the
	// session's level may not exist on the vision model, so clamp to its
	// vocabulary (model default when unset) before validating. Without a
	// swap an unsupported level is still a hard error.
	if visionSwapped && effectiveThinking != "" && !slices.Contains(model.ThinkingLevels, effectiveThinking) {
		effectiveThinking = model.DefaultThinking
	}
	if err := roles.ValidateLevel(model, effectiveThinking); err != nil {
		// Persist the user message even though validation fails, so the
		// failed turn is visible in history.
		_ = s.sessions.AppendMessage(sessionID, userMessageRecord(user))
		hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
		return err
	}

	history, err := s.LoadHistory(sessionID)
	if err != nil {
		hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
		return err
	}
	// A turn is one user message: its index is how many user messages the
	// session already holds (compaction never rewrites stored history).
	turn := turnRef{Index: countUserMessages(history), UserMessageID: "msg_" + randomHex(16)}
	if dto.Synthetic && turn.Index > 0 {
		// Wake turns belong to the user turn that started the work.
		turn.Index--
	}
	// File baselines are per turn: the first touch of a path in this turn
	// captures its "before" side, so repeated edits record the net change.
	s.snapshots.drop(sessionID)
	prompt := s.prompts.get(sessionID, systemprompt.BuildOptions{
		Cwd:   header.Cwd,
		Model: modelID,
	})

	// The session cwd is the only root a run may write to. NewGuard returns
	// nil when the header carries no cwd, which leaves the turn unguarded
	// rather than failing it.
	guard := permissions.NewGuard(header.Cwd)

	askHandler := s.decisions.AskHandlerFor(sessionID, hub)
	// Bound before the tool list: requestFullAccess closes over both.
	var registry *tools.Registry
	var executor *loop.Executor
	toolList := make([]tools.Tool, 0, len(tools.DefaultTools())+1)
	for _, t := range tools.DefaultTools() {
		switch t.Name() {
		case "ask":
			toolList = append(toolList, tools.NewAskTool(askHandler))
		case "askMany":
			toolList = append(toolList, tools.NewAskManyTool(askHandler))
		case "bash":
			if mode == permissions.PlanMode {
				// Plan mode keeps bash, but sandboxed read-only (writePlan is
				// the only file write). bashJob stays denied by its tier.
				toolList = append(toolList, tools.NewPlanModeBashToolWithCwd(s.bashJobManager(), header.Cwd, sessionID, runID))
			} else {
				toolList = append(toolList, tools.NewBashToolWithCwd(s.bashJobManager(), header.Cwd, sessionID, runID))
			}
		case "bashJob":
			toolList = append(toolList, tools.NewBashJobTool(s.bashJobManager(), sessionID))
		case "readFile", "read_file":
			toolList = append(toolList, tools.NewReadFileTool(s.ReadFileToolOptions(model, providerID, modelID, header.Cwd, pins)))
		case "renderImage":
			toolList = append(toolList, tools.NewRenderImageTool(header.Cwd))
		default:
			toolList = append(toolList, t)
		}
	}
	var projectID string
	if header.ProjectID != nil {
		projectID = *header.ProjectID
	}
	toolList = append(toolList, tools.NewMemoryTool(projectID, s.memoryRegistry()))
	toolList = append(toolList, tools.NewReadChatTool(sessionID, s.sessions))
	// writePlan is offered in plan mode only: it is the sole file write a
	// read-only run may make, and in every other mode write_file does the job.
	// requestFullAccess is registered in every mode so a stray call outside
	// plan mode gets a clear "nothing to upgrade" answer instead of an
	// unknown-tool error.
	if mode == permissions.PlanMode {
		toolList = append(toolList, tools.NewWritePlanTool(header.Cwd))
	}
	toolList = append(toolList, tools.NewRequestFullAccessTool(askHandler, func() error {
		if err := s.sessions.UpdateApprovalMode(sessionID, string(permissions.FullAccess)); err != nil {
			return err
		}
		// Bash is sandboxed read-only in plan mode; swap in the real one.
		registry.Replace(tools.NewBashTool(s.bashJobManager(), sessionID, runID))
		executor.SetMode(permissions.FullAccess)
		hub.Broadcast(loop.Event{
			Kind:         loop.EventSessionApprovalModeUpdated,
			ApprovalMode: string(permissions.FullAccess),
		})
		return nil
	}, func() bool {
		return executor != nil && executor.IsPlanMode()
	}))
	usage := &loop.UsageTracker{}
	mcpManager := s.mcpManager()
	// The setup text is frozen per session so the provider's cached prefix
	// never changes between runs. It holds everything stable (rules, skills,
	// workstation, built-in skills list, references of the capabilities that
	// are on). What varies (mode, $chat refs, capabilities enabled
	// mid-run, finished background work) rides in the request tail.
	enabled := s.enabledCapabilities(sessionID)
	frozenCaps := capabilityNames(enabled)
	setup := s.prompts.frozenSetup(sessionID, frozenCaps, func() string {
		text := strings.TrimSpace(prompt.Setup + "\n\n" + codemode.SetupHint)
		if list := builtinSkillsSetup(string(permissions.FullAccess)); list != "" {
			text = strings.TrimSpace(text + "\n\n" + list)
		}
		for _, c := range enabled {
			text = strings.TrimSpace(text + "\n\n" + c.Text())
		}
		return text
	})
	// $referenced chats resolve to a named target for this run only, never
	// transcript content, and never for synthetic wake turns whose text the
	// user did not write.
	var chatRefs string
	if !dto.Synthetic {
		chatRefs = s.chatRefSetup(sessionID, dto.Text)
	}
	toolList = replaceTool(toolList, "subagent", loop.NewSubagentTool(&loop.SubagentContext{
		Provider: provider,
		Model:    modelID,
		Tools:    toolList,
		// Subagents start from the parent's current tools, so MCP groups the
		// parent already loaded carry over, and get their own loadTools.
		// Visualize is excluded: a subagent transcript is folded into a
		// summary, so a visual made there would have no card to render into.
		ToolSource: func() []tools.Tool { return withoutTool(withoutTool(registry.Tools(), "render"), "preview") },
		NestedTools: func(nested *tools.Registry) {
			if mcpManager != nil {
				if lt := mcp.NewLoadToolsTool(mcpManager, nested); lt != nil {
					nested.Add(lt)
				}
			}
		},
		ToolDefs: func() []tools.Definition {
			var defs []tools.Definition
			for _, def := range registry.Definitions() {
				switch def.Name {
				case "code", "codeReset", "code_reset":
					defs = append(defs, def)
				}
			}
			return defs
		},
		SystemPrompt:   prompt.StableSystem,
		Setup:          setup,
		BackgroundWork: s.BackgroundWorkManager(),
		SessionID:      sessionID,
		ParentRunID:    runID,
		// The subagent authenticates as the parent run's pinned account
		// (decision 7): nested turns must not re-resolve the active one.
		AccountID: pins.forProvider(providerID),
		// A subagent inherits the parent run's mode: it holds the same tools,
		// so it must hold the same authority over them.
		ApprovalMode: mode,
		CurrentMode:  func() permissions.Mode { return executor.Mode() },
		Guard:        guard,
		OnEvent:      hub.Broadcast,
		Usage:        usage,
	}))
	registry = tools.NewRegistry(toolList...)
	// MCP servers load on demand through loadTools (kept for subagents and
	// compatibility); the REPL's native mcp.* namespace is preferred.
	if mcpManager != nil {
		if mcpLoadTool := mcp.NewLoadToolsTool(mcpManager, registry, mcp.LoadToolsOptions{
			OnLoad: func(group string) { s.groups.add(sessionID, group) },
		}); mcpLoadTool != nil {
			registry.Add(mcpLoadTool)
		}
	}
	// Capabilities that are on restore here, appended after everything else so
	// the provider's cached tool prefix stays stable. A failed load is
	// reported to the model so it says so instead of calling into the void.
	loadCtx := &loadContext{sessionID: sessionID, projectID: projectID, cwd: header.Cwd, mode: string(mode), browserHandler: s.browserManager.HandlerFor(sessionID)}
	for _, failure := range s.loadCapabilities(loadCtx, registry) {
		user.Content += "\n\n" + failure
	}
	// readSkill is rebuilt per run so it can see which capabilities are on
	// and, for the ones the agent may switch on, load their tools mid-turn.
	registry.Replace(tools.NewReadSkillTool(s.readSkillCapabilities(loadCtx, registry)))
	// Groups loaded earlier in this session are restored last, in load order —
	// the same position an in-run loadTools call appends them, so the tool
	// order matches the previous run's turns.
	if mcpManager != nil {
		for _, group := range s.groups.list(sessionID) {
			if _, _, err := mcp.LoadGroup(ctx, mcpManager, registry, group); err != nil {
				slog.Warn("restore tool group failed", "session", sessionID, "group", group, "error", err)
			}
		}
	}
	executor = loop.NewExecutor(registry, mode)
	executor.Guard = guard
	// Capture the pre-write content of every file a whole-file overwrite
	// tool is about to touch, so the change diff recorded from the result
	// event (which fires after the write) still has a real "before" side.
	executor.OnBeforeExecute = func(call tools.ToolCall, _ tools.Tool) {
		s.snapshots.SnapshotWritePaths(sessionID, writePaths(call))
	}
	executor.OnAfterExecute = func(call tools.ToolCall, result tools.ToolResult) {
		var args map[string]any
		if len(result.Args) > 0 {
			_ = json.Unmarshal(result.Args, &args)
		}
		if err := s.generateAndRecordFileChange(s.snapshots, sessionID, call.Name, call.ID, args, result.IsError, turn); err != nil {
			slog.Warn("record file change failed", "session", sessionID, "tool", call.Name, "error", err)
		}
	}
	cmManager := s.CodemodeManager()
	if cmManager == nil {
		cmManager = codemode.NewManager(mcpManager, executor.Mode)
	}
	rt, err := cmManager.Get(sessionID, executor)
	if err == nil {
		registry.Add(codemode.NewCodeTool(rt), codemode.NewCodeResetTool(rt))
	} else {
		slog.Error("failed to initialize codemode runtime", "session", sessionID, "error", err)
	}
	agent := loop.New(provider, executor, s.sessions)
	agent.Usage = usage
	agent.UserMessageID = turn.UserMessageID
	agent.ToolDefs = func() []tools.Definition {
		var defs []tools.Definition
		for _, def := range registry.Definitions() {
			switch def.Name {
			case "code", "codeReset", "code_reset":
				defs = append(defs, def)
			}
		}
		return defs
	}
	agent.SystemPrompt = prompt.StableSystem
	agent.Setup = setup
	agent.ModeNotice = func(m string) string {
		return systemprompt.ModeNotice(systemprompt.ApprovalMode(m))
	}
	agent.TurnContext = func() string {
		var parts []string
		for _, c := range s.enabledCapabilities(sessionID) {
			if !slices.Contains(frozenCaps, c.Name) {
				parts = append(parts, c.Text())
			}
		}
		if chatRefs != "" {
			parts = append(parts, chatRefs)
		}
		if work := s.backgroundContext(sessionID); work != "" {
			parts = append(parts, "<background-work>\n"+work+"\n</background-work>")
		}
		return strings.Join(nonEmpty(parts), "\n\n")
	}
	agent.SystemSections = systemSections(prompt.Sections)
	agent.Model = modelID
	agent.CacheRetention = loop.CacheLong
	// Stable per conversation, scoped by provider+model so cached prefixes
	// stay valid.
	agent.ConversationID = fmt.Sprintf("%s:%s:%s", sessionID, providerID, modelID)
	agent.ThinkingLevel = effectiveThinking
	// The run's pinned account: every provider turn (this turn, explicit
	// compaction summaries, title generation) authenticates as it.
	agent.AccountID = pins.forProvider(providerID)
	agent.Compaction = s.compactionHooks(sessionID, model, prompt.SystemPrompt, agent.ToolDefs(), pins, hub)
	agent.StripImages = stripImages

	if dto.Synthetic {
		hub.Broadcast(loop.Event{Kind: loop.EventBackgroundContinue, Text: wakeMessage(dto.woken), Message: dto.woken})
		hub.Broadcast(loop.Event{Kind: loop.EventTurnStart})
		s.notifyResumed(sessionID, wakeMessage(dto.woken))
	} else {
		hub.Broadcast(loop.Event{Kind: loop.EventTurnStart, Text: dto.Text, Source: dto.Source})
		if dto.Source != "" && turn.Index == 0 {
			label := "Scheduled automation running"
			if dto.Source == "webhook" {
				label = "Webhook event received"
			}
			s.notifyResumed(sessionID, label)
		}
	}

	// First user turn on a placeholder title: generate one in the
	// background. Only applied if still generic.
	if titles.IsGenericTitle(header.Title) && len(history) == 0 {
		go s.generateTitle(sessionID, dto.Text, providerID, modelID, hub, pins)
	}

	events, err := agent.RunWithHistory(ctx, sessionID, history, user, agent.ToolDefs())
	if err != nil {
		hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
		return err
	}
	// Translate the flat provider stream into the desktop wire
	// vocabulary: model-stream triplets bracketed by turn ids, tool phases
	// bracketed by execution start/end. Raw provider kinds (text/thinking/
	// toolCall/usage/toolResult/turnDone) never reach subscribers.
	turner := newTurnTranslator(hub)
	defer func() {
		total := usage.Snapshot().Total()
		slog.Info("run usage", "session", sessionID, "provider", providerID, "model", modelID,
			"turns", total.Turns, "input", total.Input, "cacheRead", total.CacheRead,
			"cacheWrite", total.CacheWrite, "output", total.Output, "coldMisses", total.ColdMisses,
			"missTurns", total.MissTurns, "unreported", total.UnreportedTurns,
			"hitRate", hitRate(total))
	}()
	for {
		event, err, ok := events.Next()
		if !ok {
			turner.flushTools()
			if err != nil {
				// Abort/steer is a user action, not a failure: no error
				// frame or attention banner.
				if errors.Is(err, context.Canceled) || ctx.Err() != nil {
					s.broadcastContextUsage(ctx, sessionID, hub)
					return context.Canceled
				}
				hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
				s.notifyEvent(ctx, sessionID, loop.Event{Kind: loop.EventError, Text: err.Error()})
				s.broadcastContextUsage(ctx, sessionID, hub)
				return err
			}
			s.broadcastContextUsage(ctx, sessionID, hub)
			return nil
		}

		turner.translate(event)
		s.notifyEvent(ctx, sessionID, event)
	}
}

// turnTranslator converts one agent run's flat provider events into the
// desktop wire structure: model-stream parts pass through (turn triplets arrive
// bracketed from the loop with canonical snapshots), tool phases are
// bracketed by execution start/end around results.
type turnTranslator struct {
	hub      *Hub
	calls    []tools.ToolCall
	results  []tools.ToolResult
	toolOpen bool
}

func newTurnTranslator(hub *Hub) *turnTranslator {
	return &turnTranslator{hub: hub}
}

// stripResultImages returns a copy of r with inline image parts replaced by a
// short text placeholder. Subscribers (the desktop) don't render tool-result
// images, and multi-megabyte base64 frames stall their SSE parser. The model
// still receives the original result.
func stripResultImages(r tools.ToolResult) tools.ToolResult {
	const placeholder = "[image omitted from event stream]"
	switch v := r.Content.(type) {
	case []map[string]any:
		out := make([]map[string]any, len(v))
		for i, item := range v {
			out[i] = item
			if item["type"] == "image" {
				out[i] = map[string]any{"type": "text", "text": placeholder}
			}
		}
		r.Content = out
	case []any:
		out := make([]any, len(v))
		for i, item := range v {
			out[i] = item
			if m, ok := item.(map[string]any); ok && m["type"] == "image" {
				out[i] = map[string]any{"type": "text", "text": placeholder}
			}
		}
		r.Content = out
	}
	return r
}

func (t *turnTranslator) flushTools() {
	if t.toolOpen {
		t.hub.Broadcast(loop.Event{Kind: loop.EventToolExecutionEnd, Results: t.results})
		t.calls = nil
		t.results = nil
		t.toolOpen = false
	}
}

func (t *turnTranslator) translate(event loop.Event) {
	switch event.Kind {
	case loop.EventText:
		t.hub.Broadcast(loop.Event{
			Kind: loop.EventModelStreamPart,
			Part: &consolev1.ModelStreamPart{
				Part: &consolev1.ModelStreamPart_Text{Text: event.Text},
			},
		})
	case loop.EventThinking:
		t.hub.Broadcast(loop.Event{
			Kind: loop.EventModelStreamPart,
			Part: &consolev1.ModelStreamPart{
				Part: &consolev1.ModelStreamPart_Thinking{Thinking: event.Text},
			},
		})
	case loop.EventToolCall:
		if event.Call == nil {
			return
		}
		label := tools.ToolCallLabel(event.Call.Name, event.Call.Arguments)
		flags := tools.ToolKindFlags(event.Call.Name)
		icon := tools.ToolIconKey(event.Call.Name)
		t.hub.Broadcast(loop.Event{
			Kind: loop.EventModelStreamPart,
			Part: &consolev1.ModelStreamPart{
				Part: &consolev1.ModelStreamPart_ToolCall{ToolCall: &consolev1.ToolCallPreview{
					Id: event.Call.ID, Name: event.Call.Name,
					Label: &label, KindFlags: &flags, Icon: &icon,
				}},
			},
		})
		t.calls = append(t.calls, *event.Call)
	case loop.EventToolResult:
		if event.Result == nil {
			return
		}
		if !t.toolOpen {
			t.hub.Broadcast(loop.Event{Kind: loop.EventToolExecutionStart, Calls: t.calls})
			t.toolOpen = true
		}
		ui := stripResultImages(*event.Result)
		t.hub.Broadcast(loop.Event{Kind: loop.EventToolExecutionResult, Result: &ui})
		t.results = append(t.results, ui)
	case loop.EventModelStreamEnd, loop.EventTurnEnd:
		t.flushTools()
		t.hub.Broadcast(event)
	case loop.EventModelStreamStart:
		// A new provider turn closes any dangling tool phase first,
		// keeping execution-end strictly before the next stream start.
		t.flushTools()
		t.hub.Broadcast(event)
	case loop.EventUsage, loop.EventTurnDone:
		// Token accounting and the terminal marker stay internal; they are
		// not streamed and the desktop cannot parse them.
	default:
		t.hub.Broadcast(event)
	}
}

// systemSections labels the built prompt's blocks for request breakdowns.
// hitRate is the share of input tokens served from cache, as a percentage.
func hitRate(u loop.RunUsage) string {
	all := u.Input + u.CacheRead + u.CacheWrite
	if all == 0 {
		return "n/a"
	}
	return fmt.Sprintf("%.1f%%", float64(u.CacheRead)/float64(all)*100)
}

func nonEmpty(in []string) []string {
	out := in[:0:0]
	for _, s := range in {
		if strings.TrimSpace(s) != "" {
			out = append(out, s)
		}
	}
	return out
}

func systemSections(sections []systemprompt.Section) []loop.NamedText {
	out := make([]loop.NamedText, len(sections))
	for i, section := range sections {
		out[i] = loop.NamedText{Name: section.Name, Content: section.Content}
	}
	return out
}

// suggestionModelID is the model the last turn ran on: the prompt's own
// choice, else the session's.
func suggestionModelID(s *Service, sessionID string, last Prompt) string {
	if last.ModelID != "" {
		return last.ModelID
	}
	if header, err := s.sessions.Header(sessionID); err == nil && header != nil {
		return header.ModelID
	}
	return ""
}
