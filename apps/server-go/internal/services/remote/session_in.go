package remote

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// A session that another server started, seen from the server it runs on. It is
// a chat of this Console like any other: it goes on when the other server is
// away, and the user can open it here. The other server asks about it and gets
// its report; nothing is ever sent there from here.

// Sessions is the part of Console that runs chats.
type Sessions interface {
	// Create makes the chat, unless it is there already.
	Create(ctx context.Context, c NewSession) error
	// Prompt sends the chat a prompt once, however often it is repeated.
	Prompt(chat string, p SessionPrompt) (queued bool, err error)
	// State says how far the prompt with this id has come.
	State(chat, prompt string) (SessionState, error)
	// Working reports whether one of the prompts is running or waiting to.
	Working(chat string, prompts []string) bool
	// Stop ends what these prompts started, and nothing the user started since.
	// With all, the sessions that this one started end too.
	Stop(chat string, prompts []string) error
	Answer(chat string, a SessionAnswer) error
	Read(chat string, limit, before int64) (json.RawMessage, error)

	// The rest is for the chat here that started a session on another server.
	// Following says that a report is on its way, Heard hands it over, and
	// Dropped that none will come.
	Following(n News)
	Heard(n News)
	Asked(n News, q Question)
	Dropped(n News)
}

// NewSession is a chat that is about to be made here for another server.
type NewSession struct {
	Chat string
	// Cwd and Project are folders here. Without them the chat gets an empty
	// folder of its own.
	Cwd, Project string
	Tree         *Worktree

	Provider, Model, Mode string
	Thinking              string
	// Inherited says that nobody asked for Thinking, so it is left out when the
	// model does not have it.
	Inherited bool
	// AutoSettleDays settles it after that many days without activity; 0 never.
	AutoSettleDays int
}

// SessionPrompt is one prompt for a session on another server.
type SessionPrompt struct {
	ID   string `json:"id"`
	Text string `json:"text"`
	// Mode is what the chat that sends it may do itself.
	Mode string `json:"mode"`
	// Source and SourceProvider say who sent it.
	Source         string `json:"source,omitempty"`
	SourceProvider string `json:"sourceProvider,omitempty"`
	Provider       string `json:"provider,omitempty"`
	Model          string `json:"model,omitempty"`
	Thinking       string `json:"thinking,omitempty"`
	// From is the chat that sends it. The server it arrives on fills it in.
	From string `json:"-"`
}

// The states of a prompt.
const (
	SessionRunning = "running"
	SessionQueued  = "queued"
	// SessionDone, SessionFailed and SessionStopped are how it can end.
	SessionDone    = "done"
	SessionFailed  = "failed"
	SessionStopped = "stopped"
	// SessionLost is a prompt that never got to run, and SessionGone one whose
	// chat is not there.
	SessionLost = "lost"
	SessionGone = "gone"
)

// SessionState is how far a prompt has come.
type SessionState struct {
	State     string     `json:"state"`
	Reply     string     `json:"reply,omitempty"`
	Error     string     `json:"error,omitempty"`
	Questions []Question `json:"questions,omitempty"`
	// Changed counts the files that differ from what was sent. It is nil when
	// that is not known.
	Changed *int `json:"changed,omitempty"`
}

func (s SessionState) over() bool {
	return s.State != SessionRunning && s.State != SessionQueued
}

// Question is something the session asks its user.
type Question struct {
	ID      string   `json:"id"`
	Text    string   `json:"text"`
	Options []string `json:"options,omitempty"`
	Multi   bool     `json:"multi,omitempty"`
	// UserOnly is set when it asks for more permission, which no agent may give.
	UserOnly bool `json:"userOnly,omitempty"`
}

type SessionAnswer struct {
	Question string   `json:"question"`
	Text     string   `json:"text,omitempty"`
	Multi    []string `json:"multi,omitempty"`
	// Mode is what the chat that answers may do itself.
	Mode string `json:"mode"`
}

// sessionStart asks for a new session. The code has been sent before.
type sessionStart struct {
	arriving
	Prompt    SessionPrompt `json:"prompt"`
	Mode      string        `json:"mode"`
	Thinking  string        `json:"thinking,omitempty"`
	Inherited bool          `json:"inherited,omitempty"`
	Level     int           `json:"level,omitempty"`
	// AutoSettleDays is ignored by a server that is older than it.
	AutoSettleDays int `json:"autoSettleDays,omitempty"`
}

type sessionStarted struct {
	Dir    string `json:"dir"`
	Branch string `json:"branch,omitempty"`
}

// sessionAsk is any later question about a session.
type sessionAsk struct {
	Chat string `json:"chat"`
	// ID is a prompt, and IDs are the prompts to stop.
	ID  string   `json:"id,omitempty"`
	IDs []string `json:"ids,omitempty"`
	// Seen are the open questions the caller knows of.
	Seen   []string       `json:"seen,omitempty"`
	Prompt *SessionPrompt `json:"prompt,omitempty"`
	Answer *SessionAnswer `json:"answer,omitempty"`
	Limit  int64          `json:"limit,omitempty"`
	Before int64          `json:"before,omitempty"`
}

// hosted is what is remembered about a session here that another server started.
type hosted struct {
	Chat       string `json:"chat"`
	ServerID   string `json:"serverId"`
	ServerName string `json:"serverName"`
	// From is the chat there.
	From string `json:"from"`
	// Level is how many sessions deep it is, itself included. 0 is not known.
	Level int    `json:"level,omitempty"`
	Dir   string `json:"dir"`
	// Branch is the branch made for it, if any.
	Branch string `json:"branch,omitempty"`
	// Note tells the agent where it is and who started it.
	Note string `json:"note"`
	// Prompts are the latest ones that server sent.
	Prompts []string  `json:"prompts"`
	Since   time.Time `json:"since"`
}

// maxPrompts bounds how many prompts of one session are remembered.
const maxPrompts = 50

func (s *Service) hostedPath(chat string) string {
	return filepath.Join(s.Dir, "remote", "sessions", "in", chat+".json")
}

func (s *Service) loadHosted() {
	records, _ := filepath.Glob(s.hostedPath("*"))
	for _, path := range records {
		var h hosted
		if ok, err := readJSON(path, &h); err != nil || !ok || h.Chat != strings.TrimSuffix(filepath.Base(path), ".json") {
			slog.Warn("remote: cannot read who started a session", "path", path, "error", err)
			continue
		}
		s.mu.Lock()
		s.hosted[h.Chat] = h
		s.mu.Unlock()
	}
}

func (s *Service) keepHosted(h hosted) error {
	if err := utils.WriteJSON(s.hostedPath(h.Chat), h); err != nil {
		return err
	}
	s.mu.Lock()
	s.hosted[h.Chat] = h
	s.mu.Unlock()
	return nil
}

func (s *Service) hostedBy(peerID, chat string) (hosted, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	h, ok := s.hosted[chat]
	return h, ok && h.ServerID == peerID
}

// SessionNote is what the agent of a session has to know that was started from
// another server, or "".
func (s *Service) SessionNote(chat string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.hosted[chat].Note
}

// StartedFrom says which chat on another server started a session, or "", and how
// many sessions deep that makes it.
func (s *Service) StartedFrom(chat string) (from string, level int) {
	s.mu.Lock()
	defer s.mu.Unlock()
	h := s.hosted[chat]
	return h.From, h.Level
}

// StarterOf says which chat started a session from another server, and that
// server, or "" for both.
func (s *Service) StarterOf(chat string) (from, serverID string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	h := s.hosted[chat]
	return h.From, h.ServerID
}

// unhost forgets a session that was deleted for good, and the record of its
// files.
func (s *Service) unhost(chat string) {
	s.mu.Lock()
	h, ok := s.hosted[chat]
	delete(s.hosted, chat)
	s.mu.Unlock()
	if !ok {
		return
	}
	if err := errors.Join(removeFile(s.hostedPath(chat)), s.removeWorkspace(ownerOf(h.ServerID, chat))); err != nil {
		slog.Warn("remote: could not clean up after a session", "chat", chat, "error", err)
	}
}

// startSession makes a chat here and sends it its first prompt. A repeated
// request finds what the first one did.
func (s *Service) startSession(ctx context.Context, peer cloudauth.Peer, chat string, in sessionStart) (sessionStarted, error) {
	owner := ownerOf(peer.ID, chat)
	defer s.lockHub(s.heldDir(owner))()
	h, known := s.hostedBy(peer.ID, chat)
	there, err := s.Chats.About(chat)
	if err != nil {
		return sessionStarted{}, err
	}
	if there != nil && !known {
		return sessionStarted{}, refusedf("this chat is in use on that server already")
	}
	if there == nil {
		if h, err = s.placeSession(ctx, peer, owner, chat, in); err != nil {
			return sessionStarted{}, err
		}
	}
	if err := context.Cause(ctx); err != nil {
		return sessionStarted{}, err
	}
	if err := s.promptHosted(h, in.Prompt); err != nil {
		return sessionStarted{}, err
	}
	return sessionStarted{Dir: h.Dir, Branch: h.Branch}, nil
}

// placeSession makes the folder and the chat. Until the chat exists, the folder
// is on record as one that did not arrive, so that it is removed if this stops
// half way.
func (s *Service) placeSession(ctx context.Context, peer cloudauth.Peer, owner, chat string, in sessionStart) (h hosted, err error) {
	if err := s.discard(owner); err != nil {
		return h, err
	}
	a := &Arrival{Chat: chat, Dir: s.heldDir(owner), Since: time.Now(),
		From: Origin{ServerID: peer.ID, ServerName: cleanName(peer.Name), ChatID: in.From, At: time.Now().UnixMilli()}}
	if err := errors.Join(os.MkdirAll(a.Dir, 0o700), s.saveHeld(owner, a)); err != nil {
		return h, err
	}
	defer func() {
		if err != nil {
			s.mu.Lock()
			delete(s.hosted, chat)
			s.mu.Unlock()
			if undo := errors.Join(removeFile(s.hostedPath(chat)), s.discard(owner), s.removeWorkspace(owner)); undo != nil {
				slog.Warn("remote: could not remove a session that did not start", "chat", chat, "error", undo)
			}
		}
	}()
	var notes []string
	switch in.Code {
	case codeGit:
		if notes, err = s.placeCode(ctx, peer, owner, in.arriving, a); err == nil {
			err = s.trackTree(ctx, owner, a.Tree)
		}
		if err != nil {
			return h, err
		}
		notes = append(notes, "- Ignored folders such as node_modules and build output did not come along, so install the dependencies before building or testing. Uncommitted changes and .env files did.")
	case codeFiles:
		dir, synced := s.workspaceDir(owner)
		if !synced {
			return h, errors.New("the project's files did not arrive")
		}
		a.Cwd = dir
		a.Project, _ = s.findProject(peer.ID, in.Project)
		notes = append(notes, "- It works in a copy of the project's files, in "+dir+".")
	}
	h = hosted{Chat: chat, ServerID: peer.ID, ServerName: a.From.ServerName, From: in.From, Level: in.Level, Dir: a.Cwd, Since: time.Now()}
	if a.Tree != nil {
		h.Branch = a.Tree.Branch
	}
	h.Note = strings.Join(append([]string{fmt.Sprintf("# This session was started from another server\nA session on the user's server %q started this one, which runs here. Your last reply of each run is its report, so end with what you did and what it should know. It can bring your file changes over by itself: no push is needed for that, unless you were asked to push.", h.ServerName)}, notes...), "\n")
	// Before the chat, so that nobody ever takes it for one of this server's own.
	if err := s.keepHosted(h); err != nil {
		return h, err
	}
	err = s.Sessions.Create(ctx, NewSession{Chat: chat, Cwd: a.Cwd, Project: a.Project, Tree: a.Tree,
		Provider: in.Provider, Model: in.Model, Mode: in.Mode, Thinking: in.Thinking, Inherited: in.Inherited, AutoSettleDays: in.AutoSettleDays})
	if err != nil {
		return h, err
	}
	// The chat owns the folder now.
	if err := errors.Join(os.RemoveAll(a.Dir), removeFile(a.Dir+".json")); err != nil {
		slog.Warn("remote: could not clean up after a session started", "chat", chat, "error", err)
	}
	return h, nil
}

// trackTree lets the other server ask what changed in the session's worktree, as
// it can for the folder of a chat that only works here.
func (s *Service) trackTree(ctx context.Context, owner string, tree *Worktree) error {
	ws, unlock, err := s.lockWorkspace(owner)
	if err != nil {
		return err
	}
	defer unlock()
	ws.Dir = tree.Path
	if err := utils.WriteJSON(s.workspacePath(owner), ws); err != nil {
		return err
	}
	// Files that came along although git ignores them stay known this way.
	if _, err := ws.tree(s, owner).git(ctx, "read-tree", "--reset", ws.Base); err != nil {
		return err
	}
	return os.RemoveAll(filepath.Join(s.Workspaces, owner))
}

func (s *Service) promptHosted(h hosted, p SessionPrompt) error {
	if !idPattern.MatchString(p.ID) || strings.TrimSpace(p.Text) == "" {
		return refusedf("the request could not be read")
	}
	if !slices.Contains(h.Prompts, p.ID) {
		// Before it runs, so that turning access off finds it.
		h.Prompts = append(slices.Clone(h.Prompts), p.ID)
		h.Prompts = h.Prompts[max(0, len(h.Prompts)-maxPrompts):]
		h.Since = time.Now()
		if err := s.keepHosted(h); err != nil {
			return err
		}
	}
	if p.Source != "" {
		p.Source += " on " + h.ServerName
	}
	p.From = h.From
	_, err := s.Sessions.Prompt(h.Chat, p)
	if err == nil && !s.lets(h.ServerID) {
		// Access was turned off meanwhile, before this could be found.
		err = errors.Join(errStopped, s.Sessions.Stop(h.Chat, []string{p.ID}))
	}
	return err
}

// lets reports whether a server may work here now.
func (s *Service) lets(serverID string) bool {
	settings, err := s.permissions()
	return err == nil && settings.permits(serverID)
}

// ShutOut lists the prompts of a server that may no longer work here in a
// session it started, or nil.
func (s *Service) ShutOut(chat string) []string {
	s.mu.Lock()
	h, ok := s.hosted[chat]
	s.mu.Unlock()
	if !ok || s.lets(h.ServerID) {
		return nil
	}
	return h.Prompts
}

// stopHosted ends what servers that may no longer work here started in sessions
// here. What the user started there goes on.
func (s *Service) stopHosted(allowed func(serverID string) bool) {
	s.mu.Lock()
	var stop []hosted
	for _, h := range s.hosted {
		if !allowed(h.ServerID) {
			stop = append(stop, h)
		}
	}
	s.mu.Unlock()
	for _, h := range stop {
		if s.Sessions.Working(h.Chat, h.Prompts) {
			if err := s.Sessions.Stop(h.Chat, h.Prompts); err != nil {
				slog.Warn("remote: could not stop a session", "chat", h.Chat, "error", err)
			}
		}
	}
}

// hostedWorking lists the sessions that work here for other servers now.
func (s *Service) hostedWorking() []Activity {
	s.mu.Lock()
	all := make([]hosted, 0, len(s.hosted))
	for _, h := range s.hosted {
		all = append(all, h)
	}
	s.mu.Unlock()
	var out []Activity
	for _, h := range all {
		if s.Sessions.Working(h.Chat, h.Prompts) {
			out = append(out, Activity{ServerID: h.ServerID, Server: h.ServerName, Chat: h.Chat, Since: h.Since, Doing: "a session it started"})
		}
	}
	return out
}

const (
	statePoll = 500 * time.Millisecond
	// lostFor is how long a prompt has to be nowhere before it counts as lost:
	// between leaving the queue and starting it is in neither.
	lostFor = 3 * time.Second
	// countFor is how long counting the changed files may take.
	countFor = 15 * time.Second
)

// handleSession answers a question about a session that peer started.
func (s *Service) handleSession(ctx context.Context, peer cloudauth.Peer, op string, in sessionAsk) (any, error) {
	if !idPattern.MatchString(in.Chat) {
		return nil, refusedf("bad chat id")
	}
	if op == "sessionWait" {
		return s.awaitSession(ctx, peer, in)
	}
	h, ok := s.hostedBy(peer.ID, in.Chat)
	if !ok {
		if op == "sessionStop" {
			return nil, nil // it never started, or was deleted
		}
		return nil, refusedf("that session is not on that server any more")
	}
	switch op {
	case "sessionPrompt":
		if in.Prompt == nil {
			return nil, refusedf("the request could not be read")
		}
		defer s.lockHub(s.heldDir(ownerOf(peer.ID, in.Chat)))()
		h, ok = s.hostedBy(peer.ID, in.Chat)
		if !ok {
			return nil, refusedf("that session is not on that server any more")
		}
		return nil, s.promptHosted(h, *in.Prompt)
	case "sessionStop":
		return nil, s.Sessions.Stop(in.Chat, in.IDs)
	case "sessionAnswer":
		if in.Answer == nil {
			return nil, refusedf("the request could not be read")
		}
		return nil, s.Sessions.Answer(in.Chat, *in.Answer)
	case "sessionRead":
		return s.Sessions.Read(in.Chat, in.Limit, in.Before)
	}
	return nil, refusedf("the request could not be read")
}

// awaitSession holds the request until the prompt has ended, or the session asks
// something new or no longer waits for an answer.
func (s *Service) awaitSession(ctx context.Context, peer cloudauth.Peer, in sessionAsk) (SessionState, error) {
	until := time.Now().Add(longPoll)
	var lost time.Time
	for {
		state, err := s.sessionState(peer, in)
		if err != nil {
			return state, err
		}
		if state.State != SessionLost {
			lost = time.Time{}
		} else if lost.IsZero() {
			lost = time.Now()
		}
		news := state.over() && (lost.IsZero() || time.Since(lost) >= lostFor)
		if !state.over() {
			open := make([]string, len(state.Questions))
			for i, q := range state.Questions {
				open[i] = q.ID
			}
			slices.Sort(open)
			news = !slices.Equal(open, slices.Sorted(slices.Values(in.Seen)))
		}
		if news {
			if state.over() && state.State != SessionGone {
				// The report does not wait for a slow disk.
				count, cancel := context.WithTimeout(ctx, countFor)
				if n, err := s.countChanged(count, ownerOf(peer.ID, in.Chat)); err == nil {
					state.Changed = &n
				}
				cancel()
			}
			return state, nil
		}
		if time.Now().After(until) {
			if state.State == SessionLost {
				state.State = SessionRunning
			}
			return state, nil
		}
		if err := sleep(ctx, statePoll); err != nil {
			return state, err
		}
	}
}

func (s *Service) sessionState(peer cloudauth.Peer, in sessionAsk) (SessionState, error) {
	if s.starting(peer.ID, in.Chat) {
		return SessionState{State: SessionQueued}, nil
	}
	if _, ok := s.hostedBy(peer.ID, in.Chat); !ok {
		return SessionState{State: SessionGone, Error: "That session is not on that server: it never started, or it was deleted for good."}, nil
	}
	return s.Sessions.State(in.Chat, in.ID)
}

// starting reports whether the session is still being made.
func (s *Service) starting(peerID, chat string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, t := range s.tasks {
		if t.kind == "sessionStart" && t.peer.ID == peerID && t.chat == chat && t.running() {
			return true
		}
	}
	return false
}
