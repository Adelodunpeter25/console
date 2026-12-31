package console

import (
	"context"
	"errors"
	"fmt"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/titles"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

const maxAutoSettleDays = 365

// withFamilyOptions adds what a session may ask for the ones it starts.
func withFamilyOptions(defs []methodDef) {
	for i := range defs {
		if defs[i].name == "session.prompt" {
			defs[i].args["report"] = boolean(false, "between pilots: false when no answer is needed; otherwise its reply comes back by itself")
		}
		if defs[i].name == "session.abort" {
			defs[i].description = "Stop a session's active run, as the user's Stop does. Sessions it started keep running, and prompts queued there run next: call session.clear_queue first to discard them."
		}
		if defs[i].name != "session.create" {
			continue
		}
		defs[i].args["temporary"] = boolean(false, "a hidden helper for one prompt, in this session's folder and mode, that is deleted once its report is read; takes only prompt, model, provider, thinking_level and server, where it works in this chat's own copy")
		defs[i].args["auto_settle_days"] = integer(false, "settle the session by itself after this many days without activity (1 to 365), as if the user did; left out, it never settles by itself")
	}
}

func autoSettleDays(args map[string]any) (int, error) {
	days, given, err := optionalInt(args, "auto_settle_days")
	if err == nil && given && (days < 1 || days > maxAutoSettleDays) {
		err = fmt.Errorf("auto_settle_days must be between 1 and %d, got %d", maxAutoSettleDays, days)
	}
	return days, err
}

// createTemporary starts a session that works beside its starter and is deleted
// once its report is read.
func (r *Runtime) createTemporary(ctx context.Context, caller *types.SessionHeader, args map[string]any) (*jskernel.Result, error) {
	for _, name := range []string{"project_id", "cwd", "worktree", "box", "approval_mode", "confirm_large", "auto_settle_days"} {
		if _, given := args[name]; given {
			return nil, fmt.Errorf("%s does not go with temporary: such a session works in this session's folder and mode, and is deleted once its report is read", name)
		}
	}
	prompt, err := stringArg(args, "prompt")
	if err != nil {
		return nil, err
	}
	if r.start == nil {
		return nil, errors.New("run control is unavailable")
	}
	model, _ := args["model"].(string)
	provider, _ := args["provider"].(string)
	thinking, _ := args["thinking_level"].(string)
	if model == "" {
		ownProvider, ownModel, ownThinking := r.newSessionModel(caller)
		if provider != "" && provider != ownProvider {
			return nil, errors.New("pass a model with that provider")
		}
		model, provider = ownModel, ownProvider
		if thinking == "" {
			thinking = ownThinking
		}
	} else {
		if provider == "" {
			provider = caller.Provider
		}
		if !r.modelExists(ctx, provider, model) {
			return nil, fmt.Errorf("unknown model %q for provider %q; call console.models() for valid ids", model, provider)
		}
	}
	opts := types.CreateSessionOptions{
		Title: titles.FallbackTitle(prompt), Cwd: caller.Cwd, ProjectID: caller.ProjectID, ModelID: model, Provider: provider,
		ApprovalMode: r.ceilingOrDefault(), ParentSessionID: &caller.ID, Temporary: true,
	}
	if thinking != "" {
		if err := r.validateThinking(ctx, model, provider, thinking); err != nil {
			return nil, err
		}
		opts.ThinkingLevel = &thinking
	}
	server, err := optionalString(args, "server")
	if err != nil {
		return nil, err
	}
	var there remote.Choice
	if server != "" && server != tools.LocalServer {
		if r.servers == nil {
			return nil, errors.New("other servers are not available here")
		}
		defer jskernel.PauseTimeout(ctx)()
		if there, err = r.servers.Pick(ctx, server); err != nil {
			return nil, err
		}
	}
	header, err := r.sessions.Create(opts)
	if err != nil {
		return nil, err
	}
	if there.ID != "" {
		// Its calls go there from the start, as if it had switched there itself.
		err = r.servers.SwitchTo(header.ID, there)
	}
	if err == nil {
		err = ctx.Err()
	}
	if err == nil {
		source, sourceProvider := r.callerIdentity()
		err = r.start(header.ID, prompt, source, sourceProvider, r.sessionID, model, provider, opts.ApprovalMode, thinking)
	}
	if err != nil {
		if _, dropErr := r.sessions.SoftDelete(header.ID); dropErr == nil {
			_, _ = r.sessions.PermanentDelete(header.ID)
		}
		if there.ID != "" {
			r.servers.Forget(header.ID)
		}
		return nil, err
	}
	if err := ctx.Err(); err != nil && r.abort != nil {
		// This session was stopped before it knew of the new one.
		_ = r.sessions.ReportQuietly(header.ID)
		r.abort(header.ID)
		return nil, err
	}
	header.Status = "working"
	return marshalResult(map[string]any{
		"session": header, "prompt": prompt, "approval_mode": opts.ApprovalMode, "started": true,
		"note": "you will be notified with its report when it ends; do not wait for it. After that it is gone",
	})
}
