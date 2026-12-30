package run

import (
	"context"
	"fmt"
	"log/slog"
	"maps"
	"slices"
	"strings"
	"sync"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/secrets"
)

// SetRemote attaches the account's other servers. Without it chats only work
// on this one.
func (s *Service) SetRemote(r *remote.Service) {
	s.remote = r
	s.consoleManager.SetServers(r)
}

// ForgetRemote removes what a deleted chat left on other servers.
func (s *Service) ForgetRemote(sessionID string) {
	if s.remote != nil {
		s.leftServers.Delete(sessionID)
		s.latestPrompts.Delete(sessionID)
		s.lastStopped.Delete(sessionID)
		s.remote.Forget(sessionID)
	}
}

// remoteContext is what the agent is told about its other servers before its
// next step. stale is set when its REPL started before the feature was on.
func (s *Service) remoteContext(sessionID string, stale bool) []string {
	if s.remote == nil {
		return nil
	}
	on := s.remote.Switched(sessionID)
	if !s.remote.On() {
		if on.ID != "" {
			if err := s.remote.SwitchTo(sessionID, remote.Choice{}); err != nil {
				slog.Warn("remote: cannot switch a chat back", "session", sessionID, "error", err)
				return nil
			}
			s.leftServers.Store(sessionID, on.Name)
		}
		left, ok := s.leftServers.Load(sessionID)
		if !ok {
			return nil
		}
		return []string{fmt.Sprintf("Working on other servers was turned off, and what ran on %q was stopped. From now on every call runs on this chat's own server.", left)}
	}
	s.leftServers.Delete(sessionID)
	parts := []string{s.remote.Reminder(on), s.remote.Pending(sessionID)}
	if away := s.remote.SessionsElsewhere(sessionID); away != "" {
		parts = append(parts, "Sessions you started on other servers that are still working: "+away+". You are notified when one ends or asks something, so do not wait for them.")
	}
	if stale && s.remote.Available() {
		parts = append(parts, "Working on other servers was turned on after this REPL started, so server(...) and console.server do not exist in it yet. If you need another server, call codeReset first. That clears every variable and store() value, so keep what you still need.")
	}
	return parts
}

// extraSections are the prompt sections that only this chat gets.
func (s *Service) extraSections(ctx context.Context, sessionID string) map[string]string {
	out := map[string]string{}
	maps.Copy(out, s.serversSection(ctx))
	maps.Copy(out, s.familySections(sessionID))
	if note := s.sessions.MoveNote(sessionID); note != "" {
		out["moved"] = note
	}
	if s.remote != nil {
		if note := s.remote.SessionNote(sessionID); note != "" {
			out["started-from"] = note
		}
	}
	return out
}

// serversSection tells the agent about the other servers, when there are any.
func (s *Service) serversSection(ctx context.Context) map[string]string {
	if s.remote == nil {
		return nil
	}
	if text := s.remote.Describe(ctx); text != "" {
		return map[string]string{"servers": text}
	}
	return nil
}

// chatServers is how one agent's calls reach the other servers: a chat's own,
// or one of its subagents'.
type chatServers struct {
	s     *Service
	lc    *loadContext
	turns *turnTracker
	runID string
	// here runs calls on this server.
	here *loop.Executor
	// own holds a subagent's switch. A chat's is kept with the chat.
	own *ownSwitch
}

type ownSwitch struct {
	mu     sync.Mutex
	choice remote.Choice
}

// startingOn is the switch of a subagent that begins on server.
func (s *Service) startingOn(server string) *ownSwitch {
	own := &ownSwitch{}
	if server != "" {
		own.choice = remote.Choice{ID: server, Name: s.remote.NameOf(server)}
	}
	return own
}

func (s *Service) chatServers(lc *loadContext, turns *turnTracker, runID string, here *loop.Executor, own *ownSwitch) tools.ServerCalls {
	if s.remote == nil {
		return nil
	}
	return &chatServers{s: s, lc: lc, turns: turns, runID: runID, here: here, own: own}
}

func (c *chatServers) Run(ctx context.Context, server string, call tools.ToolCall) tools.ToolResult {
	var res tools.ToolResult
	var err error
	switch call.Name {
	case "showMedia", "preview":
		if !c.s.remote.On() {
			// Without a file from there, nothing else would refuse it.
			err = remote.ErrOff
			break
		}
		res, err = c.show(ctx, server, call)
	case "serverPort":
		res, err = c.port(ctx, server, call)
	case "subagent":
		res, err = c.startSubagent(ctx, server, call)
	default:
		res, err = c.s.callServer(ctx, c.lc, c.turns.current(), c.runID, server, call)
	}
	switch {
	case ctx.Err() != nil && (err != nil || res.IsError):
		res = tools.ToolResult{Content: "Tool execution cancelled by user abort.", IsError: true}
	case err != nil:
		res = tools.ToolResult{Content: err.Error(), IsError: true}
	}
	res.ToolCallID, res.ToolName, res.Args = call.ID, call.Name, call.Arguments
	return loop.RedactResult(res)
}

// startSubagent starts a subagent here that works on another server from its
// first call. From then on its switch is its own.
func (c *chatServers) startSubagent(ctx context.Context, server string, call tools.ToolCall) (tools.ToolResult, error) {
	on, err := c.s.remote.Pick(ctx, server)
	if err != nil {
		return tools.ToolResult{}, err
	}
	return c.here.Execute(loop.WithStartServer(ctx, loop.StartServer{Server: on.ID, Note: c.s.remote.Reminder(on)}), call)
}

// show runs a tool that shows a file in the chat, which happens here: only the
// file comes from the other server.
func (c *chatServers) show(ctx context.Context, server string, call tools.ToolCall) (tools.ToolResult, error) {
	var in map[string]any
	if err := json.Unmarshal(call.Arguments, &in); err != nil {
		return tools.ToolResult{}, err
	}
	path, _ := in["path"].(string)
	path = strings.TrimSpace(path)
	lower := strings.ToLower(path)
	inline := path == "" || strings.HasPrefix(lower, "data:")
	if strings.HasPrefix(lower, "http://") || strings.HasPrefix(lower, "https://") {
		inline = true
	}
	if !inline {
		resume := jskernel.PauseTimeout(ctx)
		// The file may be one that this chat just wrote here.
		if permissions.Normalize(c.lc.mode()) != permissions.PlanMode {
			if _, err := c.s.remote.Sync(ctx, server, c.lc.sessionID, c.lc.cwd, remote.SyncOptions{}); err != nil {
				resume()
				return tools.ToolResult{}, err
			}
		}
		file, err := c.s.remote.FetchFile(ctx, server, c.lc.sessionID, path)
		resume()
		if err != nil {
			return tools.ToolResult{}, err
		}
		in["path"] = file
		if call.Arguments, err = json.Marshal(in); err != nil {
			return tools.ToolResult{}, err
		}
	}
	return c.here.Execute(ctx, call)
}

// port does for a port of another server what console.port does for one here.
func (c *chatServers) port(ctx context.Context, server string, call tools.ToolCall) (tools.ToolResult, error) {
	var res tools.ToolResult
	var in struct {
		Action string `json:"action"`
		Port   int    `json:"port"`
	}
	if err := json.Unmarshal(call.Arguments, &in); err != nil {
		return res, fmt.Errorf("port must be a whole number such as 3000")
	}
	ports, chat := c.s.ports, c.lc.sessionID
	if ports == nil {
		return res, fmt.Errorf("ports service is unavailable")
	}
	describe := func(f *remote.Forward, url string) map[string]any {
		return map[string]any{"server": f.Server, "server_port": f.Port, "port": f.Local, "url": url}
	}
	switch in.Action {
	case "forward":
		if in.Port < 1 || in.Port > 65535 {
			return res, fmt.Errorf("port must be between 1 and 65535, got %d", in.Port)
		}
		f, err := c.s.remote.ForwardPort(ctx, server, chat, in.Port,
			func(local int) bool { return slices.Contains(ports.Forwarded(), local) },
			func(local int) { ports.Remove(local, "") })
		if err != nil {
			return res, err
		}
		open, err := ports.Forward(f.Local, c.lc.projectID)
		if err != nil {
			c.s.remote.CloseForward(server, chat, f.Local)
			return res, err
		}
		res.Content = describe(f, open.URL)
	case "list":
		urls := map[int]string{}
		for _, p := range ports.List(c.lc.projectID) {
			urls[p.Port] = p.URL
		}
		out := []map[string]any{}
		for _, f := range c.s.remote.Forwards(chat) {
			if f.Server == c.s.remote.NameOf(server) {
				out = append(out, describe(f, urls[f.Local]))
			}
		}
		res.Content = out
	case "unforward":
		if !c.s.remote.CloseForward(server, chat, in.Port) {
			return res, fmt.Errorf("port %d is not currently forwarded", in.Port)
		}
		res.Content = map[string]any{"success": true}
	default:
		return res, fmt.Errorf("console.port.%s does not exist", in.Action)
	}
	return res, nil
}

func (c *chatServers) current() remote.Choice {
	if c.own == nil {
		return c.s.remote.Switched(c.lc.sessionID)
	}
	c.own.mu.Lock()
	defer c.own.mu.Unlock()
	return c.own.choice
}

func (c *chatServers) Current() (id, name string) {
	now := c.current()
	return now.ID, now.Name
}

func (c *chatServers) List(ctx context.Context) (any, error) {
	return c.s.remote.Servers(ctx, c.lc.cwd)
}

func (c *chatServers) JobServer(jobID string) string {
	return c.s.remote.JobServer(c.lc.sessionID, jobID)
}

func (c *chatServers) JobsElsewhere() string { return c.s.remote.JobsElsewhere(c.lc.sessionID) }

func (c *chatServers) Name(server string) string { return c.s.remote.NameOf(server) }

func (c *chatServers) Use(ctx context.Context, server string) (string, error) {
	var next remote.Choice
	if server != tools.LocalServer {
		var err error
		if next, err = c.s.remote.Pick(ctx, server); err != nil {
			return "", err
		}
	}
	if c.own != nil {
		c.own.mu.Lock()
		c.own.choice = next
		c.own.mu.Unlock()
	} else if err := c.s.remote.SwitchTo(c.lc.sessionID, next); err != nil {
		return "", err
	}
	if next.ID == "" {
		return "Back on this chat's own server.", nil
	}
	return fmt.Sprintf("Now working on %s. This stays on in later code calls until you call console.server.use(\"local\").", next.Name), nil
}

func (s *Service) callServer(ctx context.Context, lc *loadContext, turn turnRef, runID, server string, call tools.ToolCall) (tools.ToolResult, error) {
	mode := permissions.Normalize(lc.mode())
	var res tools.ToolResult
	var opts struct {
		ConfirmLarge bool `json:"confirmLarge"`
		FullHistory  bool `json:"fullHistory"`
		// Session is one that this chat started there, whose files are meant
		// instead of the ones this chat's own calls work on.
		Session string `json:"session"`
	}
	switch call.Name {
	case "serverSync", "serverPull":
		if mode == permissions.PlanMode {
			return res, fmt.Errorf("plan mode is read-only, so no code is moved between servers. Call await requestFullAccess('short reason') if the user asked you to do the work")
		}
	}
	switch call.Name {
	case "serverSync", "serverChanges", "serverPull":
		if err := json.Unmarshal(call.Arguments, &opts); err != nil {
			return res, err
		}
		// Moving code can take longer than a script may run.
		defer jskernel.PauseTimeout(ctx)()
	}
	there := lc.sessionID
	if opts.Session != "" {
		if owner, on, ok := s.remote.Elsewhere(opts.Session); !ok || owner != lc.sessionID || call.Name == "serverSync" {
			return res, fmt.Errorf("session must be the id of a session that this chat started on another server, and only changes() and pull() take one")
		} else if on != s.remote.NameOf(server) {
			return res, fmt.Errorf("session %s is on %q: call server(%q)", opts.Session, on, on)
		}
		there = opts.Session
	}
	switch call.Name {
	case "serverSync":
		note, err := s.remote.Sync(ctx, server, lc.sessionID, lc.cwd, remote.SyncOptions{Large: opts.ConfirmLarge, History: opts.FullHistory})
		if note == "" {
			note = "The code there is up to date."
		}
		res.Content = note
		return res, err
	case "serverChanges":
		in, err := s.remote.Changes(ctx, server, there, lc.cwd, opts.ConfirmLarge)
		if err != nil {
			return res, err
		}
		res.Content = map[string]any{"files": nonNil(in.Files), "conflicts": nonNil(in.Conflicts), "diff": in.Diff}
		return res, nil
	case "serverPull":
		var paths []string
		in, err := s.remote.Pull(ctx, server, there, lc.cwd, opts.ConfirmLarge, func(changing []string) {
			paths = changing
			s.snapshots.SnapshotWritePaths(lc.sessionID, changing)
		})
		for _, path := range paths {
			if recordErr := s.recordNetChange(s.snapshots, lc.sessionID, path, call.ID, turn); recordErr != nil {
				slog.Warn("record file change failed", "session", lc.sessionID, "path", path, "error", recordErr)
			}
		}
		if err != nil {
			return res, err
		}
		out := map[string]any{"files": nonNil(in.Files), "conflicts": nonNil(in.Conflicts)}
		if len(in.Conflicts) > 0 {
			out["note"] = "The files under conflicts were changed on both servers and now hold conflict markers here. Settle them before going on."
		}
		res.Content = out
		return res, nil
	case "browser", "computer", "sim":
		if !s.remote.On() {
			return res, remote.ErrOff
		}
		if err := s.readSkillFirst(lc, call.Name); err != nil {
			return res, err
		}
	}

	switch call.Name {
	case "bash", "readFile", "listDir", "glob", "grep", "viewMedia", "writeFile", "editFile", "batchWrite":
		if mode == permissions.PlanMode {
			break
		}
		resume := jskernel.PauseTimeout(ctx)
		_, err := s.remote.Sync(ctx, server, lc.sessionID, lc.cwd, remote.SyncOptions{})
		resume()
		if err != nil {
			return res, err
		}
	}
	repo := ""
	if call.Name == "github" {
		repo = s.remote.RepoOf(ctx, lc.cwd)
	}
	out, peer, err := s.remote.Call(ctx, server, remote.Exec{
		Chat: lc.sessionID, Mode: string(mode), Tool: call.Name, Args: []byte(call.Arguments), Value: jskernel.WantsRawValue(ctx), Repo: repo,
	})
	if err != nil {
		return res, err
	}
	res.IsError = out.IsError
	content := decodeContent(out.Content)
	hint := ""
	if call.Name == "bash" && out.IsError {
		if hint = s.remote.HistoryHint(lc.sessionID, peer, contentText(content)); hint != "" {
			content = appendText(content, hint)
		}
	}
	if out.JobID != "" {
		s.remote.AddJob(lc.sessionID, out.JobID, peer)
		s.watchRemoteJob(peer, lc.sessionID, runID, call, out.JobID)
		content = appendText(content, fmt.Sprintf("It runs on %s: bashJob with its id looks at it or stops it. If it serves a page, server(%q).console.port.forward({port}) opens that page for the user.", peer.Name, peer.Name))
	}
	res.Content = content
	if out.Value {
		res.Content = jskernel.RawValue{Value: content}
	}
	if len(out.Data) > 0 {
		var data any
		if err := json.Unmarshal(out.Data, &data); err != nil {
			return res, err
		}
		if fields, ok := data.(map[string]any); ok && hint != "" {
			stderr, _ := fields["stderr"].(string)
			fields["stderr"] = strings.TrimSpace(stderr + "\n" + hint)
		}
		res.Data = data
	}
	return res, nil
}

// readSkillFirst does for another server what referenceGate does here: a blind
// call could click something, so the first one answers with the instructions.
func (s *Service) readSkillFirst(lc *loadContext, tool string) error {
	name := map[string]string{"browser": "browser-use", "computer": "computer-use", "sim": "sim"}[tool]
	c, ok := CapabilityByName(name)
	// A tool that the mode does not allow is refused without its instructions.
	if !ok || !c.allowedIn(lc.mode()) || lc.caps.has(name) {
		return nil
	}
	if _, read := s.remoteSkills.LoadOrStore(lc.sessionID+"/"+name, true); read {
		return nil
	}
	return fmt.Errorf("Not run: you called %s before reading the %s skill. Here it is; read it and call again.\n\n%s", tool, name, c.Text())
}

// watchRemoteJob makes a command that goes on in the background on another
// server a piece of background work here, so the chat is told when it ends.
func (s *Service) watchRemoteJob(peer cloudauth.Peer, sessionID, runID string, call tools.ToolCall, jobID string) {
	work := s.BackgroundWorkManager()
	if work == nil {
		return
	}
	var in struct {
		Command string `json:"command"`
	}
	_ = json.Unmarshal(call.Arguments, &in)
	item, err := work.Register(background.Options{
		SessionID: sessionID, ParentRunID: runID, ParentCallID: call.ID, Kind: background.KindShell,
		Metadata: map[string]string{"command": in.Command, "server": peer.Name},
	})
	if err != nil {
		slog.Warn("remote: cannot follow a background command", "session", sessionID, "error", err)
		return
	}
	ctx, cancel := context.WithCancel(context.Background())
	_ = work.SetCancel(item.ID, func() {
		cancel()
		s.remote.KillJob(peer, sessionID, jobID)
	})
	go func() {
		defer crashreport.Recover()
		defer cancel()
		state, err := s.remote.WaitJob(ctx, peer, sessionID, jobID)
		status, failure := background.StatusCompleted, ""
		switch {
		case err != nil:
			status, failure = background.StatusFailed, "lost the command: "+err.Error()
		case state.Status == "killed":
			status, failure = background.StatusCancelled, "Command was cancelled"
		case state.Status == "expired":
			status, failure = background.StatusTimedOut, "Command timed out"
		case state.ExitCode != 0:
			status, failure = background.StatusFailed, fmt.Sprintf("Command exited with code %d", state.ExitCode)
		}
		_, _ = work.Complete(item.ID, sessionID, status, secrets.Redact(state.Output), failure,
			map[string]string{"exit_code": fmt.Sprint(state.ExitCode)})
	}()
}

// decodeContent restores a tool's content after its trip as JSON: parts have
// to be typed the way the rest of the run expects them.
func decodeContent(raw []byte) any {
	var parts []map[string]any
	if len(raw) > 0 && raw[0] == '[' && json.Unmarshal(raw, &parts) == nil {
		return parts
	}
	var content any
	if json.Unmarshal(raw, &content) != nil {
		return nil
	}
	return content
}

func contentText(content any) string {
	if text, ok := content.(string); ok {
		return text
	}
	var texts []string
	parts, _ := content.([]map[string]any)
	for _, part := range parts {
		if text, ok := part["text"].(string); ok {
			texts = append(texts, text)
		}
	}
	return strings.Join(texts, "\n")
}

func appendText(content any, text string) any {
	if old := contentText(content); old != "" {
		text = old + "\n" + text
	}
	return []map[string]any{{"type": "text", "text": text}}
}

func nonNil(list []string) []string {
	if list == nil {
		return []string{}
	}
	return list
}
