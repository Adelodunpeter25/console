package remote

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

const (
	probeTimeout = 4 * time.Second
	probeFresh   = time.Minute
	// startTries is how long a server that never answered is tried, and
	// lostAfter how long one that did answer is waited for.
	startTries = 15 * time.Second
	lostAfter  = 5 * time.Minute
	retryEvery = 2 * time.Second
)

func randomID() string {
	b := make([]byte, 12)
	_, _ = rand.Read(b)
	return hex.EncodeToString(b)
}

func shortHash(text string) string {
	sum := sha256.Sum256([]byte(text))
	return hex.EncodeToString(sum[:12])
}

// probe is what is known about whether a server answers.
type probe struct {
	at      time.Time
	online  bool
	facts   hello
	running chan struct{}
}

// exchange asks peer for something, which ends when the feature is turned off.
func (s *Service) exchange(ctx context.Context, peer cloudauth.Peer, op string, in, out any, body io.Reader, size int64, sink io.Writer) error {
	ctx, cancel := context.WithCancelCause(ctx)
	defer cancel(nil)
	id := &request{Op: op}
	s.mu.Lock()
	if s.outgoing != nil {
		s.outgoing[id] = cancel
	}
	s.mu.Unlock()
	defer func() {
		s.mu.Lock()
		delete(s.outgoing, id)
		s.mu.Unlock()
	}()
	// Checked once the request is listed: turned off before this, it is seen
	// here, and turned off later, it finds the request.
	if !s.On() {
		return ErrOff
	}
	err := s.send(ctx, peer, op, in, out, body, size, sink)
	if err != nil && context.Cause(ctx) == ErrOff {
		return ErrOff
	}
	return err
}

// stopOutgoing ends what chats here have on other servers, once the feature is
// off. all is set the first time, when there may be work running there.
func (s *Service) stopOutgoing(all bool) {
	s.closeForwards(func(*Forward) bool { return true })
	chats := map[string]bool{}
	s.mu.Lock()
	for _, cancel := range s.outgoing {
		cancel(ErrOff)
	}
	if all {
		for key := range s.links {
			chat, _, _ := strings.Cut(key, "/")
			chats[chat] = true
		}
		clear(s.jobs)
	}
	s.mu.Unlock()
	for chat := range chats {
		s.StopChat(chat)
	}
}

func (s *Service) send(ctx context.Context, peer cloudauth.Peer, op string, in, out any, body io.Reader, size int64, sink io.Writer) error {
	s.mu.Lock()
	open := s.open
	s.mu.Unlock()
	if open == nil {
		return refusedf("the direct connection to your other servers is not running on this one (it needs remote access over iroh)")
	}
	return exchange(ctx, open, peer.NodeID, op, in, out, body, size, sink)
}

// check asks peer whether it is there, sharing one question between callers.
func (s *Service) check(ctx context.Context, peer cloudauth.Peer) *probe {
	s.mu.Lock()
	p := s.probes[peer.ID]
	if p == nil {
		p = &probe{}
		s.probes[peer.ID] = p
	}
	running := p.running
	if running == nil {
		running = make(chan struct{})
		p.running = running
		go func() {
			defer crashreport.Recover()
			ctx, cancel := context.WithTimeout(context.Background(), probeTimeout)
			defer cancel()
			var facts hello
			err := s.exchange(ctx, peer, "hello", projectRef{}, &facts, nil, 0, nil)
			s.mu.Lock()
			p.at, p.online, p.running = time.Now(), err == nil || isRefused(err) && err != ErrOff, nil
			if err == nil {
				p.facts = facts
			}
			s.mu.Unlock()
			close(running)
		}()
	}
	s.mu.Unlock()
	select {
	case <-running:
	case <-ctx.Done():
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	copied := *p
	return &copied
}

// willing lists the account's servers that let others work on them.
func (s *Service) willing() []cloudauth.Peer {
	var out []cloudauth.Peer
	for _, p := range s.Peers() {
		if p.RemoteWork && p.NodeID != "" && peerPattern.MatchString(p.ID) {
			out = append(out, p)
		}
	}
	return out
}

// Available reports whether there is another server to work on.
func (s *Service) Available() bool { return s.On() && len(s.willing()) > 0 }

// ServerInfo is one of the account's other servers as the agent sees it.
type ServerInfo struct {
	Name    string `json:"name"`
	ID      string `json:"id"`
	System  string `json:"system"`
	Online  bool   `json:"online"`
	Version string `json:"version,omitempty"`
	// The rest is known only for a server that answered.
	HasProject *bool `json:"has_project,omitempty"`
	// ProjectDir is that server's own copy, which plan mode can read.
	ProjectDir    string `json:"project_dir,omitempty"`
	ScreenControl *bool  `json:"screen_control,omitempty"`
	PlanCommands  *bool  `json:"plan_mode_commands,omitempty"`
	// Note says why the rest is missing.
	Note string `json:"note,omitempty"`
}

func systemName(os string) string {
	switch os {
	case "darwin":
		return "macOS"
	case "linux":
		return "Linux"
	case "windows":
		return "Windows"
	}
	return os
}

// Servers describes them in detail, asking each one now.
func (s *Service) Servers(ctx context.Context, cwd string) ([]ServerInfo, error) {
	if !s.On() {
		return nil, ErrOff
	}
	peers := s.willing()
	out := make([]ServerInfo, len(peers))
	var ref projectRef
	if p, err := s.inspect(ctx, cwd); err == nil {
		ref = p.ref
	}
	var wg sync.WaitGroup
	for i, peer := range peers {
		wg.Add(1)
		go func() {
			defer crashreport.Recover()
			defer wg.Done()
			info := ServerInfo{Name: cleanName(peer.Name), ID: peer.ID, System: systemName(peer.Platform), Version: peer.Version}
			ctx, cancel := context.WithTimeout(ctx, 2*probeTimeout)
			defer cancel()
			var facts hello
			err := s.exchange(ctx, peer, "hello", ref, &facts, nil, 0, nil)
			info.Online = err == nil || isRefused(err)
			switch {
			case isRefused(err):
				info.Note = "it answered, but: " + err.Error()
			case err != nil:
				info.Note = "it did not answer just now, so whether it has the project and what works there is not known"
			}
			if err == nil {
				info.System, info.Version = systemName(facts.OS)+" "+facts.Arch, facts.Version
				info.ProjectDir = facts.ProjectDir
				info.HasProject, info.ScreenControl, info.PlanCommands = &facts.HasProject, &facts.Screen, &facts.Sandbox
			}
			out[i] = info
		}()
	}
	wg.Wait()
	return out, nil
}

// cleanName keeps a server's name, which other machines choose, to one line.
func cleanName(name string) string {
	name = strings.Map(func(r rune) rune {
		if r < ' ' || r == 0x7f || r == '"' || r == '`' || r == '<' || r == '>' {
			return ' '
		}
		return r
	}, name)
	return clip(strings.Join(strings.Fields(name), " "), 80)
}

// Describe is what the agent is told about the other servers, or "" when there
// is none it can use. It answers from what is known and checks again in the
// background, waiting only for servers never asked before.
func (s *Service) Describe(ctx context.Context) string {
	if !s.On() {
		return ""
	}
	peers := s.willing()
	if len(peers) == 0 {
		return ""
	}
	wait, cancel := context.WithTimeout(ctx, probeTimeout)
	defer cancel()
	probes := make([]*probe, len(peers))
	var wg sync.WaitGroup
	for i, peer := range peers {
		s.mu.Lock()
		if p := s.probes[peer.ID]; p != nil && !p.at.IsZero() {
			copied := *p
			probes[i] = &copied
		}
		s.mu.Unlock()
		if probes[i] == nil {
			wg.Add(1)
			go func() {
				defer crashreport.Recover()
				defer wg.Done()
				probes[i] = s.check(wait, peer)
			}()
		} else if time.Since(probes[i].at) > probeFresh {
			go func() {
				defer crashreport.Recover()
				s.check(context.Background(), peer)
			}()
		}
	}
	wg.Wait()
	names := map[string]int{}
	for _, p := range peers {
		names[strings.ToLower(cleanName(p.Name))]++
	}
	var b strings.Builder
	b.WriteString("# Your user's other servers\n")
	var online, offline []string
	for i, p := range peers {
		name := cleanName(p.Name)
		if names[strings.ToLower(name)] > 1 || name == "" {
			name = p.ID
		}
		system := systemName(p.Platform)
		if probes[i] != nil && probes[i].facts.OS != "" {
			system = systemName(probes[i].facts.OS) + " " + probes[i].facts.Arch
		}
		line := fmt.Sprintf("- %q: %s, online\n", name, system)
		if probes[i] != nil && probes[i].online {
			online = append(online, line)
		} else {
			line = fmt.Sprintf("- %q: %s, offline as of the last check\n", name, system)
			offline = append(offline, line)
		}
	}
	if len(online) > 0 {
		b.WriteString("These machines also belong to the user, and you may work on them from this chat without asking:\n")
		for _, line := range online {
			b.WriteString(line)
		}
	}
	if len(offline) > 0 {
		b.WriteString("Also yours, but offline as of the last check; they may have woken since. Only try one when the user names it or the task clearly needs that specific machine or system; otherwise leave them alone and never volunteer that they are offline:\n")
		for _, line := range offline {
			b.WriteString(line)
		}
	}
	b.WriteString(serversGuide)
	return b.String()
}

const serversGuide = `
Work on this server when it can do the job. When the job needs another system, pick an online server that fits, preferring one that already has the project, and say which one you used. If the user names a server, use that one (console.server.list() says whether it is awake now). If none fits, do the work here if you can; say what you needed and why this server did not fit, and mention an offline server only when it is the one the user named or the only one that fits. Do not report offline servers in passing, and do not end a reply with which of the user's servers are offline.

In code there are three ways to choose where calls run. Names and ids both work:
1. A block, the one to prefer. Everything inside runs there, and what follows runs here again, also after an error:
   await server("name", async () => { await $` + "`cargo build`" + `; log(await file("build.log")); });
2. One call: await server("name").$` + "`cargo build`" + `; await server("name").file("build.log").
3. A switch, only when all the work is there: await console.server.use("name"). It STAYS ON in later code calls and turns until await console.server.use("local").
server("local") is this server, also while a switch is on.

- Results and errors say which server a call ran on. A call for a server that is offline fails; it never runs here instead. The online/offline state above is only as of the last check; console.server.list() checks again now, and a server listed offline may be awake by the time you call it.
- Commands, files, viewMedia, bashJob, browser, cua, sim, fetch, webSearch, github, mcp, showMedia, renderPreview, console.port and spawnContext follow the chosen server. Artifacts, ask, plans, skills, sessions and the rest of console.* stay with this chat.
- To hand over a whole piece of work, start a session there: console.session.create({server: "name", prompt}). It gets its own git worktree of this project as it is now, runs by itself even while this server sleeps, and the user can open it there. You are notified with its last reply when it ends, or when it asks something. Do this when the user asks for a session or the work can go on alone; run commands there yourself when you need each result.
- Commands and files there use this chat's own copy of the project. Before each call Console sends what changed here since last time, uncommitted work and .env files included; never push or clone for this. Use relative paths: absolute paths from this machine do not exist there.
- Files you change there stay there until you bring them back: await server("name").changes() shows the diff, await server("name").pull() applies it to this chat's folder. node_modules and build output are not sent, so the first build there starts cold.
- Git there may have the recent commits only. Committing, pushing and opening pull requests work as usual. For older git log or blame, or a merge or rebase onto something older, first call await server("name").sync({fullHistory: true}).
- Commands still running at their timeout, or started with {background: true}, become background jobs there. You are notified when they finish, as with local ones, and bashJob("output" or "kill", jobId) finds them by their id.
- Plan mode allows the same there as here: read, search, fetch, read GitHub, use the browser and simulators, and run read-only commands where that server can sandbox them. No writes and no screen control (cua). Nothing is sent in plan mode, so read that server's own copy of the project by the full path in project_dir from console.server.list().
describe("server") and readSkill("console") say more.`

// find resolves the name the agent used.
func (s *Service) find(ctx context.Context, name string) (cloudauth.Peer, error) {
	if !s.On() {
		return cloudauth.Peer{}, ErrOff
	}
	match := func() []cloudauth.Peer {
		var out []cloudauth.Peer
		for _, p := range s.Peers() {
			if p.ID == name {
				return []cloudauth.Peer{p}
			}
			if strings.EqualFold(p.Name, name) || strings.EqualFold(cleanName(p.Name), name) {
				out = append(out, p)
			}
		}
		return out
	}
	found := match()
	if len(found) == 0 || !found[0].RemoteWork {
		s.Refresh(ctx)
		found = match()
	}
	switch {
	case len(found) == 0:
		var names []string
		for _, p := range s.willing() {
			names = append(names, cleanName(p.Name))
		}
		if len(names) == 0 {
			return cloudauth.Peer{}, refusedf("no other server on this account lets you work on it")
		}
		return cloudauth.Peer{}, refusedf("there is no server %q on this account; the ones you can use are: %s", name, strings.Join(names, ", "))
	case len(found) > 1:
		var ids []string
		for _, p := range found {
			ids = append(ids, p.ID)
		}
		return cloudauth.Peer{}, refusedf("%d servers are called %q; use an id instead: %s", len(found), name, strings.Join(ids, ", "))
	case !found[0].RemoteWork:
		return cloudauth.Peer{}, refusedf("%s does not let other servers work on it. The user can turn that on there with 'console servers allow on'", cleanName(found[0].Name))
	case !peerPattern.MatchString(found[0].ID) || found[0].NodeID == "":
		return cloudauth.Peer{}, refusedf("%s has no direct connection to this server", cleanName(found[0].Name))
	}
	return found[0], nil
}

// quietFor is how long after its last answer a server is taken to be there.
const quietFor = 10 * time.Second

func (s *Service) heardFrom(peer cloudauth.Peer) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.heard[peer.ID] = time.Now()
}

// reach makes sure that peer answers before work is sent. A connection that
// went dead would otherwise hold the first request for most of a minute.
func (s *Service) reach(ctx context.Context, peer cloudauth.Peer) error {
	s.mu.Lock()
	last := s.heard[peer.ID]
	s.mu.Unlock()
	if time.Since(last) < quietFor {
		return nil
	}
	for begun := time.Now(); ; {
		try, cancel := context.WithTimeout(ctx, 2*probeTimeout)
		err := s.exchange(try, peer, "hello", projectRef{}, nil, nil, 0, nil)
		cancel()
		switch {
		case err == nil || isRefused(err):
			// Why it refuses comes with the answer to the work itself.
			s.heardFrom(peer)
			return nil
		case ctx.Err() != nil:
			return context.Cause(ctx)
		case time.Since(begun)+retryEvery > startTries:
			return offlinef("%s did not answer, so it is probably asleep or offline (%v)", cleanName(peer.Name), err)
		}
		if err := sleep(ctx, retryEvery); err != nil {
			return err
		}
	}
}

// do runs one task on peer and waits for it. The task has an id, so a request
// repeated after a dropped connection never runs it twice.
func (s *Service) do(ctx context.Context, peer cloudauth.Peer, chat, kind string, in, out any) error {
	name := cleanName(peer.Name)
	payload, err := json.Marshal(in)
	if err != nil {
		return err
	}
	if err := s.reach(ctx, peer); err != nil {
		return err
	}
	id := randomID()
	begun, contact, started := time.Now(), time.Now(), false
	for {
		var rep taskReply
		if started {
			err = s.exchange(ctx, peer, "await", taskRef{ID: id}, &rep, nil, 0, nil)
		} else {
			err = s.exchange(ctx, peer, "start", taskStart{ID: id, Kind: kind, Chat: chat, Payload: payload}, &rep, nil, 0, nil)
		}
		if ctx.Err() != nil {
			s.tell(peer, "cancel", taskRef{ID: id})
			return context.Cause(ctx)
		}
		switch {
		case errors.Is(err, ErrOff):
			s.tell(peer, "cancel", taskRef{ID: id})
			return err
		case err == nil:
			started, contact = true, time.Now()
			s.heardFrom(peer)
			if !rep.Done {
				continue
			}
			if rep.Error != "" {
				return refusedf("%s: %s", name, rep.Error)
			}
			if out == nil {
				return nil
			}
			return json.Unmarshal(rep.Result, out)
		case isRefused(err):
			return refusedf("%s: %s", name, err)
		case !started && time.Since(begun) > startTries:
			s.tell(peer, "cancel", taskRef{ID: id})
			return offlinef("%s did not answer, so it is probably asleep or offline (%v)", name, err)
		case time.Since(contact) > lostAfter:
			return offlinef("lost contact with %s while it was working. What was running there goes on for up to 30 minutes; check with server(%q).bashJob(\"list\") once it is back", name, name)
		}
		if err := sleep(ctx, retryEvery); err != nil {
			s.tell(peer, "cancel", taskRef{ID: id})
			return err
		}
	}
}

// tell passes on a stop in the background, trying again for a while in case
// the connection is down. The other server gives up on its own after losing
// contact for 30 minutes.
func (s *Service) tell(peer cloudauth.Peer, op string, ref taskRef) {
	s.tellWhile(peer, op, ref, func() bool { return true })
}

func (s *Service) tellWhile(peer cloudauth.Peer, op string, ref taskRef, wanted func() bool) {
	go func() {
		defer crashreport.Recover()
		for range 24 {
			if !wanted() {
				return
			}
			// Also while the feature is off: it only ends things there.
			err := s.send(context.Background(), peer, op, ref, nil, nil, 0, nil)
			if err == nil || isRefused(err) {
				return
			}
			time.Sleep(5 * time.Second)
		}
	}()
}

// link is one chat's use of one server.
type link struct {
	// mu keeps the code still while it is compared and moved.
	mu   sync.Mutex
	peer cloudauth.Peer
	// tree and head are what the server is known to have.
	tree, head string
	// changed counts files there that are not in the chat's folder yet.
	changed int
	// short is set while the server lacks the project's older history.
	short bool
	// note is something the agent has not been told yet.
	note string
	// calls counts what was sent, so a late stop does not end newer work.
	calls int
}

func (s *Service) linkFor(chat string, peer cloudauth.Peer) *link {
	s.mu.Lock()
	defer s.mu.Unlock()
	key := chat + "/" + peer.ID
	l := s.links[key]
	if l == nil {
		l = &link{}
		s.links[key] = l
	}
	l.peer = peer
	return l
}

func (s *Service) linksOf(chat string) []*link {
	s.mu.Lock()
	defer s.mu.Unlock()
	var out []*link
	for key, l := range s.links {
		if strings.HasPrefix(key, chat+"/") {
			out = append(out, l)
		}
	}
	return out
}

// RepoOf is the owner/name on GitHub that the project in cwd comes from, or "".
func (s *Service) RepoOf(ctx context.Context, cwd string) string {
	p, err := s.inspect(ctx, cwd)
	if err != nil {
		return ""
	}
	name, ok := strings.CutPrefix(p.ref.Key, "remote:github.com/")
	if !ok || strings.Count(name, "/") != 1 {
		return ""
	}
	return name
}

// changesFiles reports whether a tool can change the project's files.
func changesFiles(e Exec) bool {
	switch e.Tool {
	case "bash", "bashJob", "writeFile", "editFile", "batchWrite":
		return true
	}
	return false
}

// Call runs a tool on another server. The code must have been sent first.
func (s *Service) Call(ctx context.Context, server string, e Exec) (Result, cloudauth.Peer, error) {
	peer, err := s.find(ctx, server)
	if err != nil {
		return Result{}, peer, err
	}
	l := s.linkFor(e.Chat, peer)
	if err := s.remember(e.Chat, peer); err != nil {
		return Result{}, peer, err
	}
	s.mu.Lock()
	l.calls++
	s.mu.Unlock()
	var out Result
	if err := s.do(ctx, peer, e.Chat, "exec", e, &out); err != nil {
		return Result{}, peer, err
	}
	if out.Changed >= 0 {
		s.mu.Lock()
		l.changed = out.Changed
		s.mu.Unlock()
	}
	return out, peer, nil
}

// WaitJob waits for a background command on peer to end.
func (s *Service) WaitJob(ctx context.Context, peer cloudauth.Peer, chat, jobID string) (JobState, error) {
	defer s.jobEnded(chat, peer)
	contact := time.Now()
	for {
		var state JobState
		err := s.exchange(ctx, peer, "job", taskRef{Chat: chat, JobID: jobID}, &state, nil, 0, nil)
		switch {
		case ctx.Err() != nil:
			return state, context.Cause(ctx)
		case err == nil && !state.Running:
			return state, nil
		case err == nil:
			contact = time.Now()
			continue
		case isRefused(err):
			return state, err
		case time.Since(contact) > contactLimit:
			return state, errors.New("lost contact for 30 minutes, so that server stopped the command")
		}
		if err := sleep(ctx, 5*time.Second); err != nil {
			return state, err
		}
	}
}

func (s *Service) KillJob(peer cloudauth.Peer, chat, jobID string) {
	s.tell(peer, "killJob", taskRef{Chat: chat, JobID: jobID})
}

// StopChat ends everything the chat is running on other servers.
func (s *Service) StopChat(chat string) {
	for _, l := range s.linksOf(chat) {
		s.mu.Lock()
		calls := l.calls
		s.mu.Unlock()
		s.tellWhile(l.peer, "stop", taskRef{Chat: chat}, func() bool {
			s.mu.Lock()
			defer s.mu.Unlock()
			return l.calls == calls
		})
	}
}

// NotBrought says which servers hold changes that are not in the chat's folder,
// for whoever reads its report.
func (s *Service) NotBrought(chat string) string {
	var lines []string
	for _, l := range s.linksOf(chat) {
		s.mu.Lock()
		n, name := l.changed, cleanName(l.peer.Name)
		s.mu.Unlock()
		if n > 0 {
			lines = append(lines, fmt.Sprintf("Still only on %q: %d file(s) it changed there are not in its folder here yet.", name, n))
		}
	}
	slices.Sort(lines)
	return strings.Join(lines, "\n")
}

// Pending says what the agent should know before its next step: what was just
// sent, and which servers hold changes that are not in the chat's folder.
func (s *Service) Pending(chat string) string {
	var lines []string
	for _, l := range s.linksOf(chat) {
		s.mu.Lock()
		n, name, note := l.changed, cleanName(l.peer.Name), l.note
		l.note = ""
		s.mu.Unlock()
		if note != "" {
			lines = append(lines, note)
		}
		if n > 0 {
			lines = append(lines, fmt.Sprintf("%d file(s) changed on %q are not in this chat's folder yet: server(%q).changes() shows them, server(%q).pull() brings them here.", n, name, name, name))
		}
	}
	slices.Sort(lines)
	return strings.Join(lines, "\n")
}
