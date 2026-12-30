package console

import (
	"context"
	"errors"
	"fmt"
	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	boxsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func (r *Runtime) sessionsList(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	if r.sessions == nil {
		return nil, fmt.Errorf("session service is unavailable")
	}
	if err := jskernel.OnlyArgs(args, "project_id", "cwd"); err != nil {
		return nil, err
	}
	filter := session.ListFilter{}
	var err error
	if filter.ProjectID, err = optionalString(args, "project_id"); err != nil {
		return nil, err
	}
	if filter.Cwd, err = optionalString(args, "cwd"); err != nil {
		return nil, err
	}
	sessions, err := r.sessions.ListFiltered(filter)
	if err != nil {
		return nil, err
	}
	return marshalResult(sessions)
}

func (r *Runtime) sessionsRead(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	if r.sessions == nil {
		return nil, fmt.Errorf("session service is unavailable")
	}
	id, err := stringArg(args, "session_id")
	if err != nil {
		return nil, err
	}
	// limit returns only the most recent N messages; pass nextCursor back as
	// `before` to page further into history. Omitted, the whole transcript.
	limit, _, err := optionalInt(args, "limit")
	if err != nil {
		return nil, err
	}
	before, _, err := optionalInt(args, "before")
	if err != nil {
		return nil, err
	}
	if limit < 0 || before < 0 {
		return nil, fmt.Errorf("limit and before must not be negative")
	}
	includeDeleted := false
	if raw, present := args["include_deleted"]; present {
		b, ok := raw.(bool)
		if !ok {
			return nil, fmt.Errorf("include_deleted must be true or false, got %v", raw)
		}
		includeDeleted = b
	}
	var loaded *types.LoadedSession
	if includeDeleted {
		loaded, err = r.sessions.LoadIncludingDeleted(id, int64(limit), int64(before))
	} else {
		loaded, err = r.sessions.Load(id, int64(limit), int64(before))
	}
	if err != nil {
		return nil, err
	}
	if loaded == nil {
		if h, herr := r.sessions.HeaderIncludingDeleted(id); herr == nil && h != nil && h.DeletedAt != nil {
			if deleted, _ := args["include_deleted"].(bool); !deleted {
				return nil, fmt.Errorf("session %q is deleted; pass include_deleted: true to read it", id)
			}
		}
		return nil, fmt.Errorf("session %q not found", id)
	}
	return marshalResult(loaded)
}

// maxLevel is how deep sessions can go: one, the ones it starts, and the ones
// those start.
const maxLevel = 3

// levelOf counts from the top-level session down, across servers. A parent in the
// trash still counts; one deleted for good does not.
func (r *Runtime) levelOf(header *types.SessionHeader) (int, error) {
	level := 1
	for header.ParentSessionID != nil && level < maxLevel {
		parent, err := r.sessions.HeaderIncludingDeleted(*header.ParentSessionID)
		if err != nil {
			return 0, err
		}
		if parent == nil {
			break
		}
		header = parent
		level++
	}
	if r.servers != nil {
		if _, there := r.servers.StartedFrom(header.ID); there > 1 {
			level += there - 1
		}
	}
	return level, nil
}

func (r *Runtime) sessionsCreate(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	if r.sessions == nil {
		return nil, fmt.Errorf("session service is unavailable")
	}
	prompt, _ := args["prompt"].(string)
	model, _ := args["model"].(string)
	provider, _ := args["provider"].(string)
	approval, _ := args["approval_mode"].(string)
	thinking, _ := args["thinking_level"].(string)
	projectID, _ := args["project_id"].(string)
	cwd, _ := args["cwd"].(string)

	var callingHeader *types.SessionHeader
	if r.sessionID != "" {
		if h, err := r.sessions.Header(r.sessionID); err == nil && h != nil {
			callingHeader = h
		}
	}
	var parentID *string
	level := 0
	if callingHeader != nil {
		var err error
		if level, err = r.levelOf(callingHeader); err != nil {
			return nil, err
		}
	}
	if callingHeader != nil && callingHeader.Temporary {
		return nil, errors.New("no session was started: a temporary session cannot start one; say in your final reply what still needs a session")
	}
	if callingHeader != nil && session.PilotEnabled() {
		if level >= maxLevel {
			return nil, fmt.Errorf("no session was started: sessions can be three levels deep, and this one is already on the third; use spawnContext for a helper, or say in your final reply what still needs a session")
		}
		parentID = &callingHeader.ID
	}
	temporary, err := optionalBool(args, "temporary", false)
	if err != nil {
		return nil, err
	}
	autoSettle, err := autoSettleDays(args)
	if err != nil {
		return nil, err
	}
	if (temporary || autoSettle > 0) && parentID == nil {
		return nil, errors.New("temporary and auto_settle_days only work while the Pilot experiment is on")
	}
	if temporary {
		return r.createTemporary(ctx, callingHeader, args)
	}
	if server, err := optionalString(args, "server"); err != nil {
		return nil, err
	} else if server != "" && server != tools.LocalServer {
		return r.createElsewhere(ctx, server, level+1, autoSettle, args)
	}

	// When model is omitted, inherit the calling session's model, provider,
	// and thinking level.
	if model == "" && callingHeader != nil && callingHeader.ModelID != "" {
		ownProvider, ownModel, ownThinking := r.newSessionModel(callingHeader)
		// The model picked for a pilot's sessions belongs to its own provider.
		if provider != "" && provider != ownProvider && (ownProvider != callingHeader.Provider || ownModel != callingHeader.ModelID) {
			return nil, errors.New("pass a model with that provider")
		}
		model = ownModel
		if provider == "" {
			provider = ownProvider
		}
		if thinking == "" {
			thinking = ownThinking
		}
	}
	if model != "" && provider == "" && callingHeader != nil {
		provider = callingHeader.Provider
		if !r.modelExists(ctx, provider, model) {
			return nil, fmt.Errorf("unknown model %q for provider %q; pass provider, or call console.models() for valid ids", model, provider)
		}
	}
	if asked, _ := args["model"].(string); asked != "" && session.PilotEnabled() && !r.modelExists(ctx, provider, model) {
		return nil, fmt.Errorf("unknown model %q for provider %q; call console.models() for valid ids", model, provider)
	}
	// With no folder named, the new session works where this one does.
	var sharedWorktree *types.SessionWorktree
	if cwd == "" && projectID == "" && callingHeader != nil {
		cwd = callingHeader.Cwd
		if callingHeader.ProjectID != nil {
			projectID = *callingHeader.ProjectID
		}
		_, wantsWorktree := args["worktree"].(map[string]any)
		wantsBox, _ := args["box"].(bool)
		switch isolated := wantsWorktree || wantsBox; {
		// A new isolated copy comes from the original folder: this session's
		// own copy is removed along with its chat.
		case isolated && callingHeader.Worktree != nil:
			cwd = callingHeader.Worktree.Repo
		case isolated && callingHeader.Box != nil:
			cwd = callingHeader.Box.Source
		default:
			sharedWorktree = callingHeader.Worktree
		}
	}
	if cwd == "" && projectID != "" && r.projects != nil {
		project, err := r.projects.Get(projectID)
		if err != nil {
			return nil, err
		}
		cwd = project.Path
	}
	// A new session may never hold more authority than the run creating it,
	// except that a pilot in plan mode may start one with full access.
	// An omitted mode inherits the ceiling itself.
	var clampNote string
	if approval == "" {
		approval = r.ceilingOrDefault()
	} else {
		effective, _, note, err := clampApproval(r.childCeiling(callingHeader, nil), approval)
		if err != nil {
			return nil, err
		}
		approval, clampNote = effective, note
	}
	var thinkingPtr *string
	if thinking != "" {
		if err := r.validateThinking(ctx, model, provider, thinking); err != nil {
			return nil, err
		}
		thinkingPtr = &thinking
	}
	var projectPtr *string
	if projectID != "" {
		projectPtr = &projectID
	}
	var worktree *types.CreateWorktreeSpec
	if raw, ok := args["worktree"].(map[string]any); ok {
		worktree = &types.CreateWorktreeSpec{}
		worktree.Branch, _ = raw["branch"].(string)
		worktree.BaseBranch, _ = raw["base_branch"].(string)
	}
	boxRequested, err := optionalBool(args, "box", false)
	if err != nil {
		return nil, err
	}
	if boxRequested {
		if worktree != nil {
			return nil, fmt.Errorf("box and worktree are mutually exclusive")
		}
		if cwd == "" {
			return nil, fmt.Errorf("Box sessions need a source directory: pass cwd or project_id.")
		}
		if !boxsvc.Supported() {
			return nil, fmt.Errorf("%s", boxsvc.ErrUnsupported.Error())
		}
		if r.boxProvision == nil {
			return nil, fmt.Errorf("box provisioning is unavailable")
		}
	}
	// Making a worktree can take a while, so with a parent to report to it is made
	// in the background, as the apps do.
	launchWorktree := worktree != nil && parentID != nil && r.worktreeLaunch != nil
	createSpec := worktree
	if launchWorktree {
		createSpec = nil
	}
	header, err := r.sessions.Create(types.CreateSessionOptions{Title: "", Cwd: cwd, ProjectID: projectPtr, ModelID: model, Provider: provider, ApprovalMode: approval, ThinkingLevel: thinkingPtr, Worktree: createSpec, ResolvedWorktree: sharedWorktree, ParentSessionID: parentID, AutoSettleDays: autoSettle})
	if err != nil {
		return nil, err
	}
	if boxRequested || launchWorktree {
		launch := services.LaunchPrompt{Text: prompt, ModelID: model, Provider: provider, ApprovalMode: approval, Thinking: thinking}
		started := prompt != ""
		if started && parentID != nil {
			launch.Source, launch.SourceProvider = r.callerIdentity()
			launch.SenderSessionID = r.sessionID
			if err := r.sessions.StartChildLaunch(header.ID, *parentID); err != nil {
				return nil, err
			}
			r.sessions.PublishChildren(*parentID)
		}
		// The run service owns the shared launch flows: make the folder in the
		// background, then run the prompt when it is there. The launch state
		// shows up on the session header like any UI-launched one.
		if launchWorktree {
			r.worktreeLaunch(header.ID, *worktree, launch)
		} else {
			r.boxProvision(header.ID, cwd, launch)
		}
		if started && r.sessionID != "" && parentID == nil {
			_, _ = r.startBackgroundWait(sessionWait{r: r, ids: []string{header.ID}, mode: "all"}, waitBackgroundMax)
		}
		return marshalResult(map[string]any{
			"session": header, "prompt": prompt, "approval_mode": approval,
			"started": started, "provisioning": true,
		})
	}
	if prompt != "" && r.start != nil {
		src, srcProvider := r.callerIdentity()
		if err := r.start(header.ID, prompt, src, srcProvider, r.sessionID, model, provider, approval, thinking); err != nil {
			return nil, err
		}
	}
	// The header was read before the run started, so it still says idle. When a
	// prompt was started the session is running; say so rather than leaving the
	// caller to poll.
	started := prompt != "" && r.start != nil
	if started {
		header.Status = "working"
		// Watch the new run for its creator: the creator's own turn may end
		// long before this run does, and it should still get the result. A run
		// with a parent reports by itself.
		if r.sessionID != "" && parentID == nil {
			_, _ = r.startBackgroundWait(sessionWait{r: r, ids: []string{header.ID}, mode: "all"}, waitBackgroundMax)
		}
	}
	out := map[string]any{"session": header, "prompt": prompt, "approval_mode": approval, "started": started}
	if clampNote != "" {
		out["clamped"] = clampNote
	}
	return marshalResult(out)
}

func (r *Runtime) sessionsDelete(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	if r.sessions == nil {
		return nil, fmt.Errorf("session service is unavailable")
	}
	id, err := stringArg(args, "session_id")
	if err != nil {
		return nil, err
	}
	if r.active != nil && r.active(id) {
		return nil, fmt.Errorf("cannot delete active session %q; abort it first", id)
	}
	deleted, err := r.sessions.SoftDelete(id)
	if err != nil {
		return nil, err
	}
	if !deleted {
		return nil, fmt.Errorf("session %q not found", id)
	}
	// Nobody can answer its question any more.
	if run, err := r.sessions.WaitingChildRun(id); err == nil && run != nil {
		_ = r.sessions.EndChildRun(run.RunID, session.ChildStopped, "It was deleted while it waited for the user's answer.")
	}
	if r.deleted != nil {
		r.deleted(id)
	}
	// Its temporary sessions go with it, once they have stopped.
	if ids, err := r.sessions.TemporaryChildren(id); err == nil && r.abort != nil {
		for _, child := range ids {
			r.abort(child)
		}
	}
	return &jskernel.Result{StructuredContent: json.RawMessage(`{"deleted":true}`)}, nil
}

func (r *Runtime) sessionsSettle(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	if err := r.requireSessions(); err != nil {
		return nil, err
	}
	id, err := stringArg(args, "session_id")
	if err != nil {
		return nil, err
	}
	if id == r.sessionID {
		return nil, fmt.Errorf("cannot settle the current session %q from inside it", id)
	}
	settled, err := r.sessions.Settle(id)
	if err != nil {
		return nil, err
	}
	if !settled {
		return nil, fmt.Errorf("session %q not found", id)
	}
	if r.settled != nil {
		r.settled(id)
	}
	return marshalResult(map[string]any{"settled": true, "session_id": id})
}

func (r *Runtime) sessionsUnsettle(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	if err := r.requireSessions(); err != nil {
		return nil, err
	}
	id, err := stringArg(args, "session_id")
	if err != nil {
		return nil, err
	}
	found, err := r.sessions.Unsettle(id)
	if err != nil {
		return nil, err
	}
	if !found {
		return nil, fmt.Errorf("session %q not found", id)
	}
	return marshalResult(map[string]any{"settled": false, "session_id": id})
}
