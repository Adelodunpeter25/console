package run

import (
	"context"
	"fmt"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"slices"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/codemode"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/roles"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/systemprompt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/titles"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/mcp"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/stt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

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

	defer func() { s.returnReports(sessionID, ctx.Err() != nil) }()
	if !dto.Synthetic {
		s.latestPrompts.Store(sessionID, dto.ClientMessageID)
	}
	// A synthetic turn is the server waking an idle session for finished
	// background work. The claimed results become the (hidden) user message;
	// if another turn already took them there is nothing to do.
	var woken *wake
	if dto.Synthetic {
		if woken = s.wakeContext(sessionID); woken == nil {
			if err := s.sessions.DropWakeRun(runID); err != nil {
				slog.Warn("forget empty wake failed", "session", sessionID, "error", err)
			}
			return nil
		}
		dto.Text = woken.text
	}
	s.resetWakes(header, dto)
	s.askRead(dto)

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
	joins := &joinRules{provider: providerID, model: modelID}

	// Resolve the run model (catalog hit or synthetic fallback) for
	// thinking validation and the vision fallback below.
	model := s.resolveModel(ctx, providerID, modelID)
	effectiveThinking := dto.Thinking
	// A report or another session's message names no level. Going to the model's
	// default for it would change the level back and forth, and with it the cached
	// conversation.
	if effectiveThinking == "" && session.PilotEnabled() && header.ThinkingLevel != nil && slices.Contains(model.ThinkingLevels, *header.ThinkingLevel) {
		effectiveThinking = *header.ThinkingLevel
	}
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
			if err := s.sessions.UpdateThinkingLevel(sessionID, effectiveThinking); err != nil {
				slog.Warn("save thinking level failed", "session", sessionID, "error", err)
			}
		}
	}
	var wakeLabel string
	if dto.Synthetic {
		wakeLabel = woken.label
	}
	attachments, err := normalizePromptAttachments(dto.Attachments)
	if err != nil {
		err = fmt.Errorf("Unsupported image format: %w", err)
		hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
		return err
	}
	utils.MarkHeldFilesSent(sessionID, dto.ContextFiles)
	user := loop.UserMessage{
		Role:           loop.RoleUser,
		Content:        dto.Text,
		ContextFiles:   dto.ContextFiles,
		Annotations:    dto.Annotations,
		Synthetic:      dto.Synthetic,
		Source:         dto.Source,
		SourceProvider: dto.SourceProvider,
		ApprovalMode:   string(mode),
		WakeLabel:      wakeLabel,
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
		if appendErr := s.sessions.AppendMessage(sessionID, userMessageRecord(user)); appendErr != nil {
			slog.Warn("save rejected prompt failed", "session", sessionID, "error", appendErr)
		}
		hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
		return err
	}

	if header.Pilot && dto.Source == "" && dto.Thinking != "" && effectiveThinking != "" &&
		providerID == header.Provider && modelID == header.ModelID &&
		(header.ThinkingLevel == nil || *header.ThinkingLevel != effectiveThinking) {
		if err := s.sessions.UpdateThinkingLevel(sessionID, effectiveThinking); err != nil {
			slog.Warn("save thinking level failed", "session", sessionID, "error", err)
		}
	}
	images := withImages
	if stripImages {
		images = withoutImages
	}
	// Before the prompt, so the reply takes them into account.
	if !dto.Synthetic {
		s.readReports(sessionID, string(mode))
	}
	history, err := s.LoadHistory(sessionID, images)
	if err != nil {
		hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
		return err
	}
	// A turn is one user message: its index is how many user messages the
	// session already holds (compaction never rewrites stored history).
	turn := turnRef{Index: countUserMessages(history), UserMessageID: "msg_" + randomHex(16)}
	if dto.ClientMessageID != "" {
		turn.UserMessageID = clientUserMessageID(dto.ClientMessageID)
	}
	turns := &turnTracker{next: turn.Index}
	if !dto.Synthetic {
		turns.next++
	}
	if dto.Synthetic && turn.Index > 0 {
		// Wake turns belong to the user turn that started the work.
		turn.Index--
	}
	turns.ref = turn
	// File baselines are per turn: the first touch of a path in this turn
	// captures its "before" side, so repeated edits record the net change.
	s.snapshots.drop(sessionID)
	promptOpts := systemprompt.BuildOptions{Cwd: header.Cwd, Model: modelID}
	prompt := s.sessionPrompt(sessionID, promptOpts)
	user.PromptUpdate = s.prompts.diffSetup(sessionID, promptOpts, s.extraSections(ctx, sessionID))

	// The session cwd is the only root a run may write to. NewGuard returns
	// nil when the header carries no cwd, which leaves the turn unguarded
	// rather than failing it.
	guard := permissions.NewGuard(header.Cwd)

	askHandler := s.decisions.AskHandlerFor(sessionID, hub)
	accessHandler := askHandler
	parent, err := s.sessions.ChildRunParent(runID)
	if err != nil {
		slog.Warn("read child run failed", "session", sessionID, "error", err)
	}
	var answers string
	if parent != "" {
		accessHandler = s.askAndKeep(sessionID, session.QuestionFullAccess, hub, askHandler)
		askHandler = s.askAndKeep(sessionID, session.QuestionAsk, hub, askHandler)
		if !dto.Synthetic {
			if answers = s.answersContext(sessionID, dto.Source == ""); answers != "" {
				user.PromptUpdate = strings.TrimSpace(user.PromptUpdate + "\n\n" + answers)
			}
		}
	}
	if header.Pilot {
		askHandler = s.askUnlessMessaged(sessionID, askHandler)
		accessHandler = askHandler
	}
	if header.Temporary {
		askHandler, accessHandler = askNobody, askNobody
	}
	// Bound before the tool list: requestFullAccess closes over both.
	var registry *tools.Registry
	var executor *loop.Executor
	var loadCtx *loadContext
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
		case "showMedia":
			toolList = append(toolList, tools.NewShowMediaTool(header.Cwd, sessionID, s.sessions.StoreImage))
		case "viewMedia":
			toolList = append(toolList, tools.NewViewMediaTool(tools.ViewMediaOptions{
				Cwd:                header.Cwd,
				CanSeeImages:       model.SupportsImages && DeliversToolResultImages(providerID),
				Describer:          s.imageDescriber(model, providerID, pins),
				RunModel:           modelID,
				VisionModel:        s.visionLabel(model),
				Transcriber:        stt.NewClient(""),
				SupportsPdfInput:   model.SupportsPdfInput,
				SupportsAudioInput: model.SupportsAudioInput,
				SupportsVideoInput: model.SupportsVideoInput,
			}))
		case "listDir":
			toolList = append(toolList, tools.NewListDirTool(header.Cwd))
		case "writeFile":
			toolList = append(toolList, tools.NewWriteFileTool(header.Cwd))
		case "editFile":
			toolList = append(toolList, tools.NewEditFileTool(header.Cwd))
		case "batchWrite":
			toolList = append(toolList, tools.NewBatchWriteTool(header.Cwd))
		case "glob":
			toolList = append(toolList, tools.NewGlobTool(header.Cwd))
		case "grep":
			toolList = append(toolList, tools.NewGrepTool(header.Cwd))
		default:
			toolList = append(toolList, t)
		}
	}
	var projectID string
	if header.ProjectID != nil {
		projectID = *header.ProjectID
	}
	toolList = append(toolList, tools.NewReadChatTool(sessionID, s.sessions))
	// writePlan is offered in plan mode only: it is the sole file write a
	// read-only run may make, and in every other mode write_file does the job.
	// requestFullAccess is registered in every mode so a stray call outside
	// plan mode gets a clear "nothing to upgrade" answer instead of an
	// unknown-tool error.
	if mode == permissions.PlanMode {
		toolList = append(toolList, tools.NewWritePlanTool(header.Cwd))
	}
	raiseMode := func(registry *tools.Registry, executor *loop.Executor) {
		// Bash is sandboxed read-only in plan mode; swap in the real one.
		registry.Replace(tools.NewBashToolWithCwd(s.bashJobManager(), header.Cwd, sessionID, runID))
		executor.SetMode(permissions.FullAccess)
	}
	grantFullAccess := func() error {
		if err := s.sessions.UpdateApprovalMode(sessionID, string(permissions.FullAccess)); err != nil {
			return err
		}
		raiseMode(registry, executor)
		hub.Broadcast(loop.Event{
			Kind:         loop.EventSessionApprovalModeUpdated,
			ApprovalMode: string(permissions.FullAccess),
		})
		return nil
	}
	toolList = append(toolList, tools.NewRequestFullAccessTool(accessHandler, grantFullAccess, func() bool {
		return executor != nil && executor.IsPlanMode()
	}))
	usage := &loop.UsageTracker{}
	mcpManager := s.mcpManager()
	// The setup text is frozen per session so the provider's cached prefix
	// never changes between runs. It holds everything stable (rules, skills,
	// workstation, built-in skills list, references of the capabilities that
	// are on). What varies (mode, $chat refs, capabilities enabled
	// mid-run, finished background work) rides in the request tail.
	caps := s.capabilitySnapshot(sessionID)
	enabled := enabledCapabilities(caps)
	frozenCaps := capabilityNames(enabled)
	setup, frozenCaps := s.prompts.frozenSetup(sessionID, frozenCaps, func() string {
		text := strings.TrimSpace(prompt.Setup + "\n\n" + codemode.SetupHint)
		if list := BuiltinSkillsSetup(string(permissions.FullAccess)); list != "" {
			text = strings.TrimSpace(text + "\n\n" + list)
		}
		for _, c := range enabled {
			text = strings.TrimSpace(text + "\n\n" + c.Text())
		}
		return text
	})
	for _, c := range s.prompts.unannounced(sessionID, enabled) {
		user.PromptUpdate = strings.TrimSpace(user.PromptUpdate + "\n\n" + c.Text())
	}
	s.savePrompt(sessionID)
	// $referenced chats resolve to a named target for this run only, never
	// transcript content, and never for synthetic wake turns whose text the
	// user did not write.
	var chatRefs string
	var modelRef string
	if !dto.Synthetic {
		chatRefs = s.chatRefSetup(sessionID, dto.Text)
		modelRef = modelRefHint(ctx, dto.Text)
	}
	toolList = replaceTool(toolList, "subagent", loop.NewSubagentTool(&loop.SubagentContext{
		Provider: provider,
		Model:    modelID,
		Tools:    toolList,
		// Subagents start from the parent's current tools, so MCP groups the
		// parent already loaded carry over, and get their own loadTools.
		// Visualize is excluded: a subagent transcript is folded into a
		// summary, so a visual made there would have no card to render into.
		ToolSource: func() []tools.Tool {
			ts := withoutTool(registry.Tools(), "preview")
			for _, name := range []string{"createArtifact", "updateArtifact", "readArtifact", "listArtifact", "shareArtifact", "unshareArtifact", "deleteArtifact"} {
				ts = withoutTool(ts, name)
			}
			return ts
		},
		NestedTools: func(nested *tools.Registry, nestedExecutor *loop.Executor, server string) error {
			// These act on the registry or executor they were built with, so
			// the parent's would change the parent's run instead of this one.
			nested.Replace(tools.NewRequestFullAccessTool(accessHandler, func() error {
				if err := grantFullAccess(); err != nil {
					return err
				}
				raiseMode(nested, nestedExecutor)
				return nil
			}, nestedExecutor.IsPlanMode))
			nestedCtx := *loadCtx
			nestedCtx.mode = func() string { return string(nestedExecutor.Mode()) }
			nested.Replace(tools.NewReadSkillTool(s.readSkillCapabilities(&nestedCtx, nested), header.Cwd))
			// File changes a subagent makes belong to the parent's turn.
			nestedExecutor.OnBeforeExecute = executor.OnBeforeExecute
			nestedExecutor.OnAfterExecute = executor.OnAfterExecute
			nestedExecutor.Remote = s.chatServers(&nestedCtx, turns, runID, nestedExecutor, s.startingOn(server))
			if mcpManager != nil {
				if lt := mcp.NewLoadToolsTool(mcpManager, nested); lt != nil {
					nested.Add(lt)
				}
			}
			rt, err := codemode.NewRuntime(nestedExecutor, codemode.Options{MCP: s.mcpManager, SessionID: sessionID})
			if err != nil {
				return err
			}
			nested.Add(codemode.NewCodeTool(rt), codemode.NewCodeResetTool(rt))
			return nil
		},
		ToolDefs: func() []tools.Definition {
			return registry.DefinitionsOf("code", "codeReset", "code_reset")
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
		// Detached subagents can finish after this run's hub closes. Route
		// their lifecycle events to whichever run owns the session then.
		OnEvent: func(e loop.Event) {
			if live := s.Hub(sessionID); live != nil {
				live.Broadcast(e)
			}
		},
		Usage: usage,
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
	runMode := func() string {
		if executor != nil {
			return string(executor.Mode())
		}
		return string(mode)
	}
	loadCtx = &loadContext{sessionID: sessionID, projectID: projectID, cwd: header.Cwd, mode: runMode, caps: caps, browserHandler: s.browserManager.HandlerFor(sessionID), ask: askHandler, files: filesChat(header)}
	for _, failure := range s.loadCapabilities(loadCtx, registry) {
		user.Content += "\n\n" + failure
	}
	// readSkill is rebuilt per run so it can see which capabilities are on
	// and, for the ones the agent may switch on, load their tools mid-turn.
	registry.Replace(tools.NewReadSkillTool(s.readSkillCapabilities(loadCtx, registry), header.Cwd))
	// Groups loaded earlier in this session are restored last, in load order —
	// the same position an in-run loadTools call appends them, so the tool
	// order matches the previous run's turns.
	if mcpManager != nil {
		for group, err := range mcp.RestoreGroups(ctx, mcpManager, registry, s.groups.list(sessionID)) {
			slog.Warn("restore tool group failed", "session", sessionID, "group", group, "error", err)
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
		if err := s.generateAndRecordFileChange(s.snapshots, sessionID, call.Name, call.ID, args, result.IsError, turns.current()); err != nil {
			slog.Warn("record file change failed", "session", sessionID, "tool", call.Name, "error", err)
		}
	}
	executor.Remote = s.chatServers(loadCtx, turns, runID, executor, nil)
	cmManager := s.CodemodeManager()
	if cmManager == nil {
		cmManager = codemode.NewManager(s.mcpManager, executor.Mode)
	}
	rt, err := cmManager.Get(sessionID, executor)
	// Tail-only, so the cached prefix is unaffected. Declared before the
	// closure below, which reads it on every provider request.
	var codeRuntime *codemode.Runtime
	warnFreshRuntime := false
	if err == nil {
		defer rt.ReleaseCaller(executor)
		codeRuntime = rt
		if ranCode(history) {
			rt.WarnIfNew()
			warnFreshRuntime = true
		}
		registry.Add(codemode.NewCodeTool(rt), codemode.NewCodeResetTool(rt))
	} else {
		slog.Error("failed to initialize codemode runtime", "session", sessionID, "error", err)
		registry.Add(codemode.NewFailedCodeTool(err))
	}
	agent := loop.New(provider, executor, s.sessions)
	agent.Usage = usage
	agent.UserMessageID = turn.UserMessageID
	if woken != nil {
		agent.Saved = woken.saved
	} else if answers != "" {
		agent.Saved = func() { s.answersRead(sessionID) }
	}
	if header.Pilot {
		joins.thinking = []string{"", dto.Thinking, effectiveThinking}
		joins.images = !stripImages
		joins.mode = executor.Mode
	}
	agent.Join = func(ctx context.Context, push func(loop.Event)) []loop.UserMessage {
		joined := s.joinReports(ctx, sessionID, string(executor.Mode()), turns, push)
		if header.Pilot {
			joined = append(joined, s.joinQueued(ctx, sessionID, joins, turns, push)...)
		}
		return joined
	}
	agent.Persisted = func() { s.reportsSaved(sessionID) }
	agent.ToolDefs = func() []tools.Definition {
		return registry.DefinitionsOf("code", "codeReset", "code_reset")
	}
	agent.SystemPrompt = prompt.StableSystem
	agent.Setup = setup
	agent.ModeNotice = func(m string) string {
		return systemprompt.ModeNotice(systemprompt.ApprovalMode(m))
	}
	agent.TurnContext = func() string {
		var parts []string
		if chatRefs != "" {
			parts = append(parts, chatRefs)
		}
		if modelRef != "" {
			parts = append(parts, modelRef)
		}
		if joins.takeUnanswered() {
			parts = append(parts, "[The user sent the last message while you were working. Answer it first, then carry on with what you were doing.]")
		}
		if work := s.backgroundContext(sessionID); work != "" {
			parts = append(parts, "<background-work>\n"+work+"\n</background-work>")
		}
		parts = append(parts, s.remoteContext(sessionID, codeRuntime != nil && codeRuntime.LacksServers())...)
		if warnFreshRuntime && codeRuntime != nil && codeRuntime.Fresh() {
			parts = append(parts, "[The REPL was restarted since your earlier code calls: variables, helper functions, and store() values from those calls are gone. Define anything you need in the same script before using it. Files you edited earlier are unaffected \u2014 only in-memory state was lost.]")
		}
		return strings.Join(nonEmpty(parts), "\n\n")
	}
	agent.SystemSections = systemSections(prompt.Sections)
	agent.Model = modelID
	agent.CacheRetention = loop.CacheLong
	if header.Temporary {
		// It is gone once it is done, so a longer cache would only cost more.
		agent.CacheRetention = loop.CacheShort
	}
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
		for _, work := range woken.work {
			if end := subagentEndEvent(work); end != nil {
				hub.Broadcast(*end)
			}
		}
		hub.Broadcast(loop.Event{Kind: loop.EventBackgroundContinue, Text: woken.label, Message: woken.work})
		hub.Broadcast(loop.Event{Kind: loop.EventTurnStart})
		s.notifyResumed(sessionID, woken.label)
	} else {
		wireUser := s.withImageRefs(sessionID, user)
		hub.Broadcast(loop.Event{Kind: loop.EventTurnStart, Text: dto.Text, Source: dto.Source, SourceProvider: dto.SourceProvider, User: &wireUser, UserMessageID: turn.UserMessageID})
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
		go func() {
			defer crashreport.Recover()
			s.generateTitle(sessionID, dto.Text, providerID, modelID, hub, pins)
		}()
	}

	events, err := agent.RunWithHistory(ctx, sessionID, history, user, agent.ToolDefs())
	if err != nil {
		hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
		return err
	}
	maxResults := 0
	if header.Temporary {
		maxResults = resultsLeft(history)
	}
	return s.runAgentEvents(ctx, sessionID, providerID, modelID, agent, events, hub, maxResults)

}
