package console

import (
	"cmp"
	"context"
	"errors"
	"fmt"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
)

// withSessionsElsewhere lets the session methods that also work for a session on
// another server take one.
func withSessionsElsewhere(defs []methodDef) {
	for i := range defs {
		def := &defs[i]
		switch def.name {
		case "session.create":
			def.description += " With server it runs on another of the user's servers, in its own git worktree of this chat's project as it is now, uncommitted work included; it goes on there by itself, and this session is notified when it ends or asks something."
			def.args["server"] = str(false, "name or id of another server to run it on; takes no project_id, cwd, worktree or box, and needs a prompt")
			def.args["confirm_large"] = boolean(false, "with server: the user agreed to a very large transfer")
		case "session.prompt":
			def.elsewhere = (*Runtime).promptElsewhere
		case "session.read":
			def.elsewhere = (*Runtime).readElsewhere
		case "session.wait":
			def.elsewhere = (*Runtime).sessionsWait
		case "session.abort":
			def.elsewhere = (*Runtime).abortElsewhere
		}
	}
}

// elsewhere names the server a session is on, or "" when it is not one that was
// started from here on another server.
func (r *Runtime) elsewhere(id string) (string, error) {
	if r.servers == nil {
		return "", nil
	}
	chat, server, ok := r.servers.Elsewhere(id)
	if ok && chat != r.sessionID {
		return "", fmt.Errorf("session %q is on %s and was started by session %q, which is the only one that can reach it", id, server, chat)
	}
	return server, nil
}

// authorityElsewhere is what this run may have its sessions on other servers do. A
// pilot in plan mode may give them full access, as it may here.
func (r *Runtime) authorityElsewhere() (string, error) {
	header, err := r.sessions.Header(r.sessionID)
	if err != nil {
		return "", err
	}
	if ceiling := r.childCeiling(header, nil); ceiling != r.ceiling {
		return ceiling, nil
	}
	return r.ceilingOrDefault(), nil
}

// createElsewhere starts a session on another server. level is how deep it is,
// and autoSettle the days after which it settles there.
func (r *Runtime) createElsewhere(ctx context.Context, server string, level, autoSettle int, args map[string]any) (*jskernel.Result, error) {
	if r.servers == nil || r.sessionID == "" {
		return nil, errors.New("other servers are not available here")
	}
	for _, name := range []string{"project_id", "cwd", "worktree", "box"} {
		if _, given := args[name]; given {
			return nil, fmt.Errorf("%s does not go with server: a session there always gets its own copy of this chat's project", name)
		}
	}
	prompt, err := stringArg(args, "prompt")
	if err != nil {
		return nil, err
	}
	large, err := optionalBool(args, "confirm_large", false)
	if err != nil {
		return nil, err
	}
	header, err := r.sessions.Header(r.sessionID)
	if err != nil {
		return nil, err
	}
	if header == nil {
		return nil, fmt.Errorf("session %q not found", r.sessionID)
	}
	mode, _ := args["approval_mode"].(string)
	mode, _, clampNote, err := clampApproval(r.childCeiling(header, nil), cmp.Or(mode, r.ceilingOrDefault()))
	if err != nil {
		return nil, err
	}
	if permissionsMode(r.ceilingOrDefault()) == permissions.PlanMode && permissionsMode(mode) == permissions.PlanMode {
		if r.childCeiling(header, nil) != r.ceiling {
			return nil, errors.New("no code is sent in plan mode, so a session on another server needs approval_mode: \"full-access\". Pass it if the user asked for the work")
		}
		return nil, errors.New("plan mode is read-only, so no session is started on another server. Call await requestFullAccess('short reason') if the user asked you to do the work")
	}
	req := remote.SessionRequest{Chat: r.sessionID, Large: large, Level: level, AutoSettleDays: autoSettle}
	req.Model, _ = args["model"].(string)
	req.Provider, _ = args["provider"].(string)
	req.Thinking, _ = args["thinking_level"].(string)
	if req.Model == "" {
		provider, model, thinking := r.newSessionModel(header)
		if req.Provider != "" && req.Provider != provider {
			return nil, errors.New("pass a model with that provider")
		}
		req.Model, req.Provider = model, provider
		if req.Thinking == "" && thinking != "" {
			req.Thinking, req.Inherited = thinking, true
		}
	}
	req.Provider = cmp.Or(req.Provider, header.Provider)
	req.Mode = mode
	req.Prompt.Text = prompt
	req.Prompt.Source, req.Prompt.SourceProvider = r.callerIdentity()

	// Sending the code can take longer than a script may run.
	defer jskernel.PauseTimeout(ctx)()
	started, err := r.servers.StartSession(ctx, server, req)
	if err != nil {
		return nil, err
	}
	out := map[string]any{
		"session": started, "approval_mode": mode, "started": true,
		"note": "it works on " + started.Server + " by itself; you will be notified when it ends or asks something, so end your turn or carry on with other work instead of waiting",
	}
	if started.Unsure {
		out["note"] = "the connection dropped before " + started.Server + " confirmed the start. Do not start it again: you will be notified how it turned out"
	}
	if clampNote != "" {
		out["clamped"] = clampNote
	}
	return marshalResult(out)
}

func (r *Runtime) promptElsewhere(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	id, err := stringArg(args, "session_id")
	if err != nil {
		return nil, err
	}
	mode, err := r.authorityElsewhere()
	if err != nil {
		return nil, err
	}
	p := remote.SessionPrompt{Mode: mode}
	if p.Text, err = stringArg(args, "prompt"); err != nil {
		return nil, err
	}
	if _, given := args["approval_mode"]; given {
		return nil, errors.New("the approval mode of a session on another server cannot be changed from here; leave approval_mode out")
	}
	p.Model, _ = args["model"].(string)
	p.Provider, _ = args["provider"].(string)
	p.Thinking, _ = args["thinking_level"].(string)
	p.Source, p.SourceProvider = r.callerIdentity()
	defer jskernel.PauseTimeout(ctx)()
	unsure, err := r.servers.PromptSession(ctx, id, p)
	if err != nil {
		return nil, err
	}
	note := "it runs now, or after what the session is doing; you will be notified when it ends"
	if unsure {
		note = "the connection dropped before that server confirmed. Do not send it again: you will be notified how it turned out"
	}
	return marshalResult(map[string]any{"session_id": id, "sent": true, "note": note})
}

func (r *Runtime) readElsewhere(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	id, err := stringArg(args, "session_id")
	if err != nil {
		return nil, err
	}
	limit, _, err := optionalInt(args, "limit")
	if err != nil {
		return nil, err
	}
	before, _, err := optionalInt(args, "before")
	if err != nil {
		return nil, err
	}
	if limit < 0 || before < 0 {
		return nil, errors.New("limit and before must not be negative")
	}
	defer jskernel.PauseTimeout(ctx)()
	raw, err := r.servers.ReadSession(ctx, id, int64(limit), int64(before))
	if err != nil {
		return nil, err
	}
	return &jskernel.Result{StructuredContent: raw}, nil
}

func (r *Runtime) abortElsewhere(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	id, err := stringArg(args, "session_id")
	if err != nil {
		return nil, err
	}
	defer jskernel.PauseTimeout(ctx)()
	sent, err := r.servers.StopSession(ctx, id)
	if err != nil {
		return nil, err
	}
	out := map[string]any{"aborted": sent, "session_id": id}
	if !sent {
		out["note"] = "that server cannot be reached now. The stop is saved and is sent as soon as it is back; until then the session may go on there"
	}
	return marshalResult(out)
}

// waitElsewhere answers a wait for sessions on other servers, which report by
// themselves. It returns nil when none of them is one.
func (r *Runtime) waitElsewhere(ids []string, mode string) (*jskernel.Result, error) {
	entries := make([]map[string]any, 0, len(ids))
	done := 0
	for i, id := range ids {
		server, err := r.elsewhere(id)
		if err != nil {
			return nil, err
		}
		if (server == "") != (len(entries) == 0) && i > 0 {
			return nil, errors.New("wait for sessions here and for sessions on other servers in separate calls")
		}
		if server == "" {
			continue
		}
		state, err := r.servers.WatchSession(id)
		if err != nil {
			return nil, err
		}
		entry := map[string]any{"session_id": id, "server": server, "status": state.State, "done": state.State != remote.SessionRunning}
		if entry["done"] == true {
			done++
			if state.Reply != "" {
				entry["last_reply"] = state.Reply
			}
			if state.Error != "" {
				entry["error"] = state.Error
			}
		}
		entries = append(entries, entry)
	}
	if len(entries) == 0 {
		return nil, nil
	}
	out := map[string]any{"done": done == len(entries) || mode == "any" && done > 0, "sessions": entries}
	if done < len(entries) {
		out["note"] = "you will be notified as each session ends or asks something, so end your turn or carry on with other work instead of waiting again"
	}
	return marshalResult(out)
}

// sessionsAnswer is reached only for a session that is here.
func (r *Runtime) sessionsAnswer(context.Context, map[string]any) (*jskernel.Result, error) {
	return nil, errors.New("only a session that you started on another server can be answered this way")
}

func (r *Runtime) answerElsewhere(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	id, err := stringArg(args, "session_id")
	if err != nil {
		return nil, err
	}
	mode, err := r.authorityElsewhere()
	if err != nil {
		return nil, err
	}
	answer := remote.SessionAnswer{Mode: mode}
	if answer.Question, err = stringArg(args, "question_id"); err != nil {
		return nil, err
	}
	switch given := args["answer"].(type) {
	case string:
		answer.Text = given
	case []any:
		for _, item := range given {
			option, ok := item.(string)
			if !ok {
				return nil, fmt.Errorf("answer must hold only strings, got %v", item)
			}
			answer.Multi = append(answer.Multi, option)
		}
	}
	if answer.Text == "" && len(answer.Multi) == 0 {
		return nil, errors.New("answer is required: a string, or an array of options")
	}
	defer jskernel.PauseTimeout(ctx)()
	if err := r.servers.AnswerSession(ctx, id, answer); err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"answered": true, "session_id": id})
}
