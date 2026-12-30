package remote

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"io"
	"log/slog"
	"net"
	"regexp"
	"runtime"
	"slices"
	"sort"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/version"
)

const (
	// contactLimit is how long work goes on for a server that stopped asking
	// about it.
	contactLimit = 30 * time.Minute
	// resultKept is how long a finished task can still be collected.
	resultKept = 30 * time.Minute
	tendEvery  = 2 * time.Second
)

var errStopped = errors.New("stopped")

// Exec is one tool call sent by another server.
type Exec struct {
	Chat string          `json:"chat"`
	Mode string          `json:"mode"`
	Tool string          `json:"tool"`
	Args json.RawMessage `json:"args,omitempty"`
	// Repo is the owner/name on GitHub that the chat's project comes from.
	Repo string `json:"repo,omitempty"`
	// Value asks a kernel method for its value instead of rendered parts.
	Value bool `json:"value,omitempty"`

	// Owner, Dir and Synced are set by the target, never by the caller.
	Owner  string `json:"-"`
	Dir    string `json:"-"`
	Synced bool   `json:"-"`
}

// Result is what a tool answered.
type Result struct {
	Content json.RawMessage `json:"content,omitempty"`
	Value   bool            `json:"value,omitempty"`
	Data    json.RawMessage `json:"data,omitempty"`
	IsError bool            `json:"isError,omitempty"`
	// JobID is set when the command goes on in the background.
	JobID string `json:"jobId,omitempty"`
	// Changed is how many files differ from what the chat's own server sent;
	// -1 means it was not counted.
	Changed int `json:"changed"`
}

// JobState is a background command as its own server sees it.
type JobState struct {
	Running  bool   `json:"running"`
	ExitCode int    `json:"exitCode"`
	Status   string `json:"status"`
	Output   string `json:"output"`
}

// Runner runs tools on this server for a chat that lives on another one.
type Runner interface {
	Exec(ctx context.Context, e Exec) (Result, error)
	// Job waits up to wait for a background command to end.
	Job(ctx context.Context, owner, jobID string, wait time.Duration) (JobState, error)
	KillJob(owner, jobID string) error
	// Stop ends every command of owner, and Running counts them.
	Stop(owner string)
	Running(owner string) int
	// Locate is the full path of a file the chat may read.
	Locate(owner, dir, path string) (string, error)
	// Drop also forgets browser tabs and interpreter state.
	Drop(owner string)
}

// task is one piece of work done for another server. It outlives the stream
// that started it: the caller collects the result by id.
type task struct {
	peer    cloudauth.Peer
	chat    string
	kind    string
	summary string
	started time.Time
	cancel  context.CancelCauseFunc
	done    chan struct{}

	result   json.RawMessage
	err      error
	finished time.Time
}

// guest is one chat of another server that has worked here.
type guest struct {
	peer    cloudauth.Peer
	chat    string
	contact time.Time
}

type taskStart struct {
	ID      string          `json:"id"`
	Kind    string          `json:"kind"`
	Chat    string          `json:"chat"`
	Payload json.RawMessage `json:"payload"`
}

type taskReply struct {
	Done   bool            `json:"done"`
	Error  string          `json:"error,omitempty"`
	Result json.RawMessage `json:"result,omitempty"`
}

type taskRef struct {
	ID    string `json:"id,omitempty"`
	Chat  string `json:"chat,omitempty"`
	JobID string `json:"jobId,omitempty"`
	// Sha is the archive that came with a chat whose move was cancelled.
	Sha string `json:"sha,omitempty"`
}

type hello struct {
	OS      string `json:"os"`
	Arch    string `json:"arch"`
	Version string `json:"version"`
	// Sandbox reports that Plan mode chats can run commands here.
	Sandbox bool `json:"sandbox"`
	Screen  bool `json:"screen"`
	// Protected reports that commands cannot reach Console's own folders.
	Protected  bool   `json:"protected"`
	HasProject bool   `json:"hasProject"`
	ProjectDir string `json:"projectDir,omitempty"`
}

var idPattern = regexp.MustCompile(`^[A-Za-z0-9_-]{1,80}$`)
var peerPattern = regexp.MustCompile(`^[A-Za-z0-9]{1,64}$`)

// ownerOf names a guest chat. Peer ids hold no dash, so two different guests
// never share a name, and it is safe as a folder name.
func ownerOf(peerID, chat string) string { return "remote-" + peerID + "-" + chat }

// admit decides whether nodeID, which iroh has authenticated, may work here.
func (s *Service) admit(ctx context.Context, nodeID string) (cloudauth.Peer, error) {
	settings, err := s.permissions()
	if err != nil || !settings.Allow {
		return cloudauth.Peer{}, refusedf("remote access is off on that server")
	}
	peer, ok := peerByNode(s.Peers(), nodeID)
	if !ok {
		// It may have joined since the last check-in.
		s.Refresh(ctx)
		peer, ok = peerByNode(s.Peers(), nodeID)
	}
	if !ok || !peerPattern.MatchString(peer.ID) {
		slog.Warn("remote: refused a server that is not on this account", "node_id", nodeID)
		return cloudauth.Peer{}, refusedf("this server is not on that server's account")
	}
	if !settings.permits(peer.ID) {
		return cloudauth.Peer{}, refusedf("that server does not let this one work on it")
	}
	return peer, nil
}

func peerByNode(peers []cloudauth.Peer, nodeID string) (cloudauth.Peer, bool) {
	for _, p := range peers {
		if nodeID != "" && p.NodeID == nodeID {
			return p, true
		}
	}
	return cloudauth.Peer{}, false
}

// ServeStream answers one request from another server.
func (s *Service) ServeStream(nodeID string, conn net.Conn) {
	defer conn.Close()
	ctx, cancel := context.WithCancelCause(context.Background())
	defer cancel(nil)
	stalled := time.AfterFunc(rpcTimeout, func() { cancel(context.DeadlineExceeded) })
	defer stalled.Stop()
	stream := progress{conn, func() { stalled.Reset(rpcTimeout) }}
	var upstream net.Conn
	var tunnel func()
	err := bounded(ctx, conn, func() error {
		// Decided before anything the caller says is read.
		peer, denied := s.admit(ctx, nodeID)
		r := bufio.NewReader(stream)
		var req request
		if err := readHeader(r, &req); err != nil {
			return err
		}
		if denied != nil {
			return writeHeader(stream, reply{Error: denied.Error()})
		}
		if req.Op == "port" {
			var in portRef
			_ = json.Unmarshal(req.Payload, &in)
			var err error
			if upstream, err = s.openPort(ctx, peer, in); err != nil {
				return writeHeader(stream, reply{Error: err.Error()})
			}
			if in.Check {
				_ = upstream.Close()
				return writeHeader(stream, reply{Payload: json.RawMessage("null")})
			}
			tunnel = func() { s.serveTunnel(peer, in.Chat, buffered{conn, r}, upstream) }
			return writeHeader(stream, reply{Payload: json.RawMessage("null")})
		}
		out, body, size, err := s.handle(ctx, peer, req, r)
		if err != nil {
			return writeHeader(stream, reply{Error: err.Error()})
		}
		if body != nil {
			defer body.Close()
		}
		payload, err := json.Marshal(out)
		if err != nil {
			return writeHeader(stream, reply{Error: err.Error()})
		}
		if err := writeHeader(stream, reply{Payload: payload, Size: size}); err != nil || body == nil {
			return err
		}
		_, err = io.CopyN(stream, body, size)
		return err
	})
	// A page may stay open and quiet for long, so the limit above ends here.
	if err == nil && tunnel != nil && stalled.Stop() {
		tunnel()
	} else if tunnel != nil {
		_ = upstream.Close()
	}
}

func (s *Service) handle(ctx context.Context, peer cloudauth.Peer, req request, body io.Reader) (out any, send io.ReadCloser, size int64, err error) {
	decode := func(v any) error {
		if err := json.Unmarshal(req.Payload, v); err != nil {
			return refusedf("the request could not be read")
		}
		return nil
	}
	switch req.Op {
	case "hello":
		var in projectRef
		if err = decode(&in); err == nil {
			out = s.hello(peer, in)
		}
	case "start":
		var in taskStart
		if err = decode(&in); err == nil {
			out, err = s.startTask(ctx, peer, in)
		}
	case "await":
		var in taskRef
		if err = decode(&in); err == nil {
			out, err = s.awaitTask(ctx, peer, in.ID)
		}
	case "cancel":
		var in taskRef
		if err = decode(&in); err == nil {
			s.cancelTask(peer, in.ID)
		}
	case "moveDrop":
		var in taskRef
		if err = decode(&in); err == nil && !idPattern.MatchString(in.Chat) {
			err = refusedf("bad chat id")
		}
		if err == nil {
			// Whatever still prepares the copy ends first.
			s.stopGuest(ownerOf(peer.ID, in.Chat), "the move was cancelled")
			out, err = s.moveDrop(peer, in.Chat)
		}
		if path, bad := s.inbox(peer.ID).path(in.Sha); bad == nil && err == nil {
			err = removeFile(path)
		}
	case "sessionWait", "sessionPrompt", "sessionStop", "sessionAnswer", "sessionRead":
		var in sessionAsk
		if err = decode(&in); err == nil {
			out, err = s.handleSession(ctx, peer, req.Op, in)
		}
	case "stop", "job", "killJob", "forget":
		var in taskRef
		if err = decode(&in); err != nil {
			break
		}
		if _, ok := s.hostedBy(peer.ID, in.Chat); ok {
			break // a session of this server now, whose files go when it does
		}
		if !idPattern.MatchString(in.Chat) {
			return nil, nil, 0, refusedf("bad chat id")
		}
		owner := ownerOf(peer.ID, in.Chat)
		s.touch(peer, in.Chat)
		switch req.Op {
		case "stop":
			s.stopGuest(owner, "the chat was stopped")
		case "job":
			out, err = s.Runner.Job(ctx, owner, in.JobID, longPoll)
		case "killJob":
			err = s.Runner.KillJob(owner, in.JobID)
		case "forget":
			s.stopGuest(owner, "the chat was deleted")
			s.Runner.Drop(owner)
			err = s.removeWorkspace(owner)
		}
	case "putOffset", "put", "get":
		var in transferRef
		if err = decode(&in); err != nil {
			break
		}
		switch req.Op {
		case "putOffset":
			out, err = s.inbox(peer.ID).offset(in)
		case "put":
			err = s.inbox(peer.ID).receive(in, body, req.Size)
		case "get":
			send, size, err = s.outbox(peer.ID).open(in)
		}
	default:
		err = refusedf("that server runs an older version of Console and does not know %q; update it", req.Op)
	}
	return out, send, size, err
}

func (s *Service) hello(peer cloudauth.Peer, ref projectRef) hello {
	out := hello{OS: runtime.GOOS, Arch: runtime.GOARCH, Version: version.Commit()}
	if s.Facts != nil {
		out.Sandbox, out.Screen, out.Protected = s.Facts()
	}
	if ref.Name != "" {
		if dir, ok := s.findProject(peer.ID, ref); ok {
			out.HasProject, out.ProjectDir = true, dir
		}
	}
	return out
}

func (s *Service) touch(peer cloudauth.Peer, chat string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	owner := ownerOf(peer.ID, chat)
	g := s.guests[owner]
	if g == nil {
		g = &guest{}
		s.guests[owner] = g
	}
	g.peer, g.chat, g.contact = peer, chat, time.Now()
}

// startTask begins work once per id: a caller that lost the reply sends the
// same request again and gets the same task.
func (s *Service) startTask(ctx context.Context, peer cloudauth.Peer, in taskStart) (taskReply, error) {
	if !idPattern.MatchString(in.ID) || !idPattern.MatchString(in.Chat) {
		return taskReply{}, refusedf("bad task id")
	}
	run, summary, err := s.work(peer, in)
	if err != nil {
		return taskReply{}, err
	}
	key := peer.ID + "/" + in.ID
	taskCtx, cancel := context.WithCancelCause(context.Background())
	t := &task{peer: peer, chat: in.Chat, kind: in.Kind, summary: summary, started: time.Now(), cancel: cancel, done: make(chan struct{})}
	s.mu.Lock()
	if _, known := s.tasks[key]; known {
		s.mu.Unlock()
		cancel(nil)
		return s.awaitTask(ctx, peer, in.ID)
	}
	s.tasks[key] = t
	s.mu.Unlock()
	s.touch(peer, in.Chat)

	// Checked again now that the task is listed: a switch turned off before
	// this point is seen here, and one turned off later finds the task.
	if settings, err := s.permissions(); err != nil || !settings.permits(peer.ID) {
		cancel(errStopped)
	}
	go func() {
		defer crashreport.Recover()
		var result any
		err := errors.New("the tool crashed on that server")
		defer func() {
			raw, encodeErr := json.Marshal(result)
			if err == nil {
				err = encodeErr
			}
			s.record(t, err)
			s.mu.Lock()
			t.result, t.err, t.finished = raw, err, time.Now()
			s.mu.Unlock()
			close(t.done)
			cancel(nil)
		}()
		if err = context.Cause(taskCtx); err == nil {
			result, err = run(taskCtx)
		}
		if cause := context.Cause(taskCtx); cause != nil {
			err = cause
		}
	}()
	return s.awaitTask(ctx, peer, in.ID)
}

// work resolves a task to what it does, without starting it.
func (s *Service) work(peer cloudauth.Peer, in taskStart) (run func(context.Context) (any, error), summary string, err error) {
	bad := refusedf("the request could not be read")
	switch in.Kind {
	case "exec":
		var e Exec
		if json.Unmarshal(in.Payload, &e) != nil || e.Chat != in.Chat {
			return nil, "", bad
		}
		e.Owner = ownerOf(peer.ID, in.Chat)
		return func(ctx context.Context) (any, error) { return s.exec(ctx, peer, e) }, describeExec(e), nil
	case "syncState":
		var in2 projectRef
		if json.Unmarshal(in.Payload, &in2) != nil {
			return nil, "", bad
		}
		return func(ctx context.Context) (any, error) { return s.syncState(ctx, peer, in.Chat, in2) }, "compare code", nil
	case "syncApply":
		var a syncApply
		if json.Unmarshal(in.Payload, &a) != nil {
			return nil, "", bad
		}
		return func(ctx context.Context) (any, error) { return s.applySync(ctx, peer, in.Chat, a) }, "receive code", nil
	case "syncOlder":
		var o olderRequest
		if json.Unmarshal(in.Payload, &o) != nil {
			return nil, "", bad
		}
		return func(ctx context.Context) (any, error) { return nil, s.takeOlder(ctx, peer, o) }, "receive older history", nil
	case "changes":
		var c changesRequest
		if json.Unmarshal(in.Payload, &c) != nil {
			return nil, "", bad
		}
		return func(ctx context.Context) (any, error) { return s.packChanges(ctx, peer, in.Chat, c) }, "send changes back", nil
	case "accepted":
		var c changesRequest
		if json.Unmarshal(in.Payload, &c) != nil {
			return nil, "", bad
		}
		return func(ctx context.Context) (any, error) {
			return nil, s.changesAccepted(ctx, peer, in.Chat, c.Commit)
		}, "changes brought back", nil
	case "moveCheck":
		var q moveQuestion
		if json.Unmarshal(in.Payload, &q) != nil {
			return nil, "", bad
		}
		return func(ctx context.Context) (any, error) { return s.moveCheck(ctx, peer, q) }, "ask about moving a chat", nil
	case "movePrepare":
		var a arriving
		if json.Unmarshal(in.Payload, &a) != nil {
			return nil, "", bad
		}
		return func(ctx context.Context) (any, error) { return nil, s.movePrepare(ctx, peer, in.Chat, a) }, "receive a chat", nil
	case "moveActivate":
		return func(context.Context) (any, error) { return s.moveActivate(peer, in.Chat) }, "continue a moved chat here", nil
	case "moveDrop":
		return func(context.Context) (any, error) { return s.moveDrop(peer, in.Chat) }, "give up a moved chat", nil
	case "sessionStart":
		var n sessionStart
		if json.Unmarshal(in.Payload, &n) != nil {
			return nil, "", bad
		}
		return func(ctx context.Context) (any, error) { return s.startSession(ctx, peer, in.Chat, n) }, "start a session: " + clip(n.Prompt.Text, 500), nil
	case "file":
		var f fileRequest
		if json.Unmarshal(in.Payload, &f) != nil {
			return nil, "", bad
		}
		return func(ctx context.Context) (any, error) { return s.packFile(ctx, peer, in.Chat, f) }, "send file " + clip(f.Path, 500), nil
	}
	return nil, "", refusedf("that server runs an older version of Console and does not know %q; update it", in.Kind)
}

func (s *Service) exec(ctx context.Context, peer cloudauth.Peer, e Exec) (Result, error) {
	var err error
	if e.Dir, e.Synced, err = s.guestDir(e.Owner); err != nil {
		return Result{}, err
	}
	out, err := s.Runner.Exec(ctx, e)
	if err != nil {
		return out, err
	}
	out.Changed = -1
	if e.Synced && out.JobID == "" && changesFiles(e) {
		if n, err := s.countChanged(ctx, e.Owner); err == nil {
			out.Changed = n
		}
	}
	return out, nil
}

// guestDir is where a guest chat works.
func (s *Service) guestDir(owner string) (dir string, synced bool, err error) {
	if dir, synced = s.workspaceDir(owner); dir == "" {
		dir, err = s.scratchDir(owner)
	}
	return dir, synced, err
}

func (s *Service) awaitTask(ctx context.Context, peer cloudauth.Peer, id string) (taskReply, error) {
	s.mu.Lock()
	t := s.tasks[peer.ID+"/"+id]
	s.mu.Unlock()
	if t == nil {
		return taskReply{}, refusedf("that server no longer has this work: it restarted, or the result was kept too long. Check what happened there before running it again")
	}
	s.touch(peer, t.chat)
	wait := time.NewTimer(longPoll)
	defer wait.Stop()
	select {
	case <-t.done:
	case <-wait.C:
		return taskReply{}, nil
	case <-ctx.Done():
		return taskReply{}, ctx.Err()
	}
	out := taskReply{Done: true, Result: t.result}
	if t.err != nil {
		out.Error, out.Result = t.err.Error(), nil
	}
	return out, nil
}

func (s *Service) cancelTask(peer cloudauth.Peer, id string) {
	if !idPattern.MatchString(id) {
		return
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	t := s.tasks[peer.ID+"/"+id]
	if t == nil {
		// It may have overtaken the request that starts the work, which then
		// finds it stopped already.
		t = &task{peer: peer, started: time.Now(), finished: time.Now(), err: errStopped, done: make(chan struct{}), cancel: func(error) {}}
		close(t.done)
		s.tasks[peer.ID+"/"+id] = t
	}
	t.cancel(errStopped)
}

// stopGuest ends everything a guest chat is running here.
func (s *Service) stopGuest(owner, why string) {
	s.mu.Lock()
	for _, t := range s.tasks {
		if ownerOf(t.peer.ID, t.chat) == owner {
			t.cancel(errors.New(why))
		}
	}
	s.closeTunnels(owner)
	s.mu.Unlock()
	s.Runner.Stop(owner)
}

func (t *task) running() bool {
	select {
	case <-t.done:
		return false
	default:
		return true
	}
}

// Enforce stops work that the settings or the account no longer allow. It runs
// when either changes, and every few seconds because the command line changes
// the settings files from another process.
func (s *Service) Enforce() {
	s.enforceMu.Lock()
	defer s.enforceMu.Unlock()
	on := s.On()
	settings, err := s.permissions()
	peers := s.Peers()
	type stop struct{ owner, why string }
	var stops []stop
	s.mu.Lock()
	for owner, g := range s.guests {
		onAccount := slices.ContainsFunc(peers, func(p cloudauth.Peer) bool { return p.ID == g.peer.ID })
		switch {
		case err != nil || !settings.permits(g.peer.ID):
			stops = append(stops, stop{owner, "remote access was turned off on that server"})
		case !onAccount:
			stops = append(stops, stop{owner, "this server is no longer on that server's account"})
		case time.Since(g.contact) > contactLimit:
			stops = append(stops, stop{owner, "that server lost contact with this one"})
		}
	}
	// Forgotten before the work is stopped, not after: a chat that is let back
	// in meanwhile would otherwise run without being listed, and turning access
	// off again would miss it.
	for _, x := range stops {
		delete(s.guests, x.owner)
	}
	s.mu.Unlock()
	for _, x := range stops {
		s.stopGuest(x.owner, x.why)
	}
	s.stopHosted(func(id string) bool {
		return err == nil && settings.permits(id) && slices.ContainsFunc(peers, func(p cloudauth.Peer) bool { return p.ID == id })
	})
	was := s.was
	s.was.known, s.was.on, s.was.shared = true, on, settings.Allow
	if !on {
		s.stopOutgoing(was.on)
	}
	if was.known && (was.on != on || was.shared != settings.Allow) && s.Announce != nil {
		s.Announce()
	}
	s.mu.Lock()
	for key, t := range s.tasks {
		if !t.finished.IsZero() && time.Since(t.finished) > resultKept {
			delete(s.tasks, key)
		}
	}
	s.mu.Unlock()
}

func (s *Service) tend() {
	for range time.Tick(tendEvery) {
		s.Enforce()
		s.awake.set(s.Busy())
	}
}

// Busy reports whether this server is doing something for another one.
func (s *Service) Busy() bool { return len(s.Working()) > 0 }

// Activity is one chat of another server that is working here now.
type Activity struct {
	ServerID string    `json:"serverId"`
	Server   string    `json:"server"`
	Chat     string    `json:"chat"`
	Since    time.Time `json:"since"`
	Doing    string    `json:"doing"`
	Commands int       `json:"commands"`
}

// Working lists the guests with something running, oldest first.
func (s *Service) Working() []Activity {
	s.mu.Lock()
	byOwner := map[string]*Activity{}
	for owner, g := range s.guests {
		byOwner[owner] = &Activity{ServerID: g.peer.ID, Server: g.peer.Name, Chat: g.chat, Since: g.contact}
	}
	busy := map[string]bool{}
	for _, t := range s.tasks {
		owner := ownerOf(t.peer.ID, t.chat)
		if a := byOwner[owner]; a != nil && t.running() {
			busy[owner] = true
			if a.Doing == "" || t.started.Before(a.Since) {
				a.Since, a.Doing = t.started, clip(t.summary, 200)
			}
		}
	}
	s.mu.Unlock()
	out := []Activity{}
	for owner, a := range byOwner {
		if a.Commands = s.Runner.Running(owner); a.Commands > 0 || busy[owner] {
			out = append(out, *a)
		}
	}
	out = append(out, s.hostedWorking()...)
	sort.Slice(out, func(i, j int) bool { return out[i].Since.Before(out[j].Since) })
	return out
}

func clip(text string, max int) string {
	if len(text) <= max {
		return text
	}
	return strings.ToValidUTF8(text[:max], "") + "…"
}

// describeExec is the log's account of a call: the command or the paths, never
// the contents of a file.
func describeExec(e Exec) string {
	var in struct {
		Command, Cwd, Path, Root, Pattern, Action, JobID, Code, URL, Query, Method string
		Files                                                                      []struct{ Path string }
		Args                                                                       struct{ ID, Server, Tool, Name string }
	}
	_ = json.Unmarshal(e.Args, &in)
	// A page's address can carry a key after its path.
	address, _, _ := strings.Cut(in.URL, "?")
	parts := []string{e.Tool}
	for _, v := range []string{in.Command, in.Code, in.Action, in.JobID, in.Pattern, in.Path, in.Root, in.Cwd, address, in.Query, in.Method, in.Args.ID, in.Args.Server, in.Args.Tool, in.Args.Name} {
		if v != "" {
			parts = append(parts, v)
		}
	}
	for _, f := range in.Files {
		parts = append(parts, f.Path)
	}
	return clip(strings.Join(parts, " "), 2000)
}
