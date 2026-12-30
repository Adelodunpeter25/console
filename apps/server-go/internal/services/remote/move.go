package remote

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

// Moving a chat to another server, seen from the server it leaves. One copy at
// most is ever in use:
//
//  1. Everything is copied while the chat here takes no prompts. The other
//     server keeps the copy aside, where nobody can use it. Until now a failure
//     or a restart on either side leaves the chat here as it was.
//  2. The chat here is marked as moved, on disk. It stays locked from then on,
//     also after a restart.
//  3. The other server is told to bring its copy into use, again and again until
//     it answers. Being told twice changes nothing.
//  4. The chat here is deleted like any other, and keeps the mark.

// Chats is the part of Console that knows what a chat consists of.
type Chats interface {
	// Busy returns a MoveError while something in the chat is running. Hold does
	// too, and otherwise stops prompts to the chat until Release.
	Busy(chat string) error
	Hold(chat, server string) error
	Release(chat string)
	// About describes a chat, deleted or not. It is nil when there is none.
	About(chat string) (*ChatInfo, error)
	// Pack lists what belongs to the chat. It may write files into dir.
	Pack(ctx context.Context, chat, dir string) ([]Item, error)
	// Mark records where a chat went, and nil that it is in use here again.
	Mark(chat string, to *Moved) error
	Marked() ([]Moved, error)
	// Retire marks a chat as in use elsewhere and deletes it, both or neither.
	Retire(chat string, to Moved) error
	// Changed tells the apps to look at the chat again.
	Changed(chat string)
	// ChildrenChanged tells them that a session the chat started changed.
	ChildrenChanged(chat string)

	// Providers lists the models this server can use, and has reports one.
	Providers(ctx context.Context, provider, model string) (list []Provider, has bool)
	// Prepare makes a copy that arrived fit for this server. Nobody sees it yet.
	Prepare(ctx context.Context, a *Arrival) error
	// Activate brings the copy into use. It can be repeated.
	Activate(a *Arrival) error
	// Discard removes what an Activate that failed left behind.
	Discard(a *Arrival)
	// Taken forgets that a deleted chat owned the branch, which a new one uses.
	Taken(repo, branch string) error
}

type ChatInfo struct {
	Cwd, Provider, Model string
	// Scratch is set when the chat works in a folder of its own, not a project.
	Scratch   bool
	Moved     *Moved
	MovedFrom *Origin
}

// Provider is a model provider that a server is signed in to.
type Provider struct {
	Name        string  `json:"name"`
	DisplayName string  `json:"displayName"`
	Models      []Model `json:"models"`
}

type Model struct {
	ID       string `json:"id"`
	Provider string `json:"provider"`
}

// Moved says where a chat of this server went.
type Moved struct {
	SessionID  string `json:"sessionId"`
	ServerID   string `json:"serverId"`
	ServerName string `json:"serverName"`
	ChatID     string `json:"chatId"`
	At         int64  `json:"at"`
	// Pending is set until the other server says that the chat is in use there.
	Pending bool `json:"pending"`
	// Left names what could not go along.
	Left []string `json:"left,omitempty"`
}

// Origin says where a chat of this server came from.
type Origin struct {
	ServerID   string `json:"serverId"`
	ServerName string `json:"serverName"`
	ChatID     string `json:"chatId"`
	At         int64  `json:"at"`
}

// The states of a move.
const (
	movePreparing = "preparing"
	moveSending   = "sending"
	moveUnpacking = "unpacking"
	moveFinishing = "finishing"
	moveDone      = "moved"
	moveFailed    = "failed"
	moveCancelled = "cancelled"
)

// Move is a move that is under way or has just ended.
type Move struct {
	ID         string `json:"id"`
	ServerID   string `json:"serverId"`
	ServerName string `json:"serverName"`
	ChatID     string `json:"chatId"`
	State      string `json:"state"`
	SentBytes  int64  `json:"sentBytes"`
	TotalBytes int64  `json:"totalBytes"`
	Waiting    string `json:"waiting"`
	Error      string `json:"error"`
	Code       string `json:"code"`
	Size       int64  `json:"size"`
	StartedAt  int64  `json:"startedAt"`
}

// MoveError says why a chat cannot be moved, with a code the apps go by.
type MoveError struct {
	Code, Reason string
	Size         int64
	// To is set when the chat is elsewhere already, or on its way for good.
	To *Moved
}

func (e *MoveError) Error() string { return e.Reason }

func moveError(code, format string, args ...any) *MoveError {
	return &MoveError{Code: code, Reason: fmt.Sprintf(format, args...)}
}

// tooLarge is a transfer that the user has to agree to first.
type tooLarge struct{ size int64 }

func (e *tooLarge) Error() string {
	return fmt.Sprintf("this is a transfer of %.1f GB", float64(e.size)/(1<<30))
}

func asMoveError(err error) *MoveError {
	var known *MoveError
	var large *tooLarge
	switch {
	case errors.As(err, &known):
		return known
	case errors.As(err, &large):
		return &MoveError{Code: "large", Reason: large.Error(), Size: large.size}
	case errors.Is(err, ErrOff):
		return moveError("off", "Multi-server is turned off on this server.")
	case isOffline(err):
		return moveError("offline", "%s", err)
	case isRefused(err):
		return moveError("refused", "%s", err)
	}
	return moveError("failed", "%s", err)
}

// moving is a move of a chat that lives here.
type moving struct {
	chat   string
	cancel context.CancelFunc
	// ended is closed once nothing is left to do or to undo.
	ended chan struct{}

	// step is held while the other server is asked about its copy, so that only
	// one answer at a time decides what happens here.
	step sync.Mutex

	mu    sync.Mutex
	state Move
	moved Moved
	// archive is the last one that was sent.
	archive string
}

func (m *moving) view() *Move {
	m.mu.Lock()
	defer m.mu.Unlock()
	copied := m.state
	return &copied
}

func (m *moving) over() bool {
	return slices.Contains([]string{moveDone, moveFailed, moveCancelled}, m.view().State)
}

func (s *Service) moveOf(chat string) *moving {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.moves[chat]
}

// setMove changes a move's state and lets the apps know when that is news.
func (s *Service) setMove(m *moving, change func(*Move)) {
	m.mu.Lock()
	was := m.state
	change(&m.state)
	// The apps hear of a finished move when the chat is deleted.
	news := m.state.State != moveDone && (was.State != m.state.State || was.Waiting != m.state.Waiting)
	m.mu.Unlock()
	if news {
		s.Chats.Changed(m.chat)
	}
}

func (s *Service) peerByID(id string) (cloudauth.Peer, bool) {
	for _, p := range s.Peers() {
		if p.ID == id {
			return p, true
		}
	}
	return cloudauth.Peer{}, false
}

// MoveTarget is a server as the menu shows it.
type MoveTarget struct {
	ID       string `json:"id"`
	Name     string `json:"name"`
	Platform string `json:"platform"`
	Allows   bool   `json:"allows"`
	Online   bool   `json:"online"`
}

// MoveStatus is what the apps need to offer a move and to follow one.
type MoveStatus struct {
	CanMove   bool         `json:"canMove"`
	Reason    string       `json:"reason"`
	Code      string       `json:"code"`
	Servers   []MoveTarget `json:"servers"`
	Move      *Move        `json:"move"`
	Moved     *Moved       `json:"moved"`
	MovedFrom *Origin      `json:"movedFrom"`
}

var errNoChat = moveError("not_found", "This chat does not exist.")

func (s *Service) MoveStatus(ctx context.Context, chat string) (*MoveStatus, error) {
	info, err := s.Chats.About(chat)
	if err != nil {
		return nil, err
	}
	if info == nil {
		return nil, errNoChat
	}
	out := &MoveStatus{Servers: []MoveTarget{}, Moved: info.Moved, MovedFrom: info.MovedFrom}
	m := s.moveOf(chat)
	if m != nil {
		out.Move = m.view()
	}
	cannot := func(err *MoveError) (*MoveStatus, error) {
		out.Code, out.Reason = err.Code, err.Reason
		return out, nil
	}
	switch {
	case m != nil && !m.over():
		return cannot(MovingError(out.Move.ServerName))
	case info.Moved != nil:
		return cannot(MovedError(*info.Moved))
	case !s.On():
		return cannot(asMoveError(ErrOff))
	}
	if len(s.Peers()) == 0 {
		s.Refresh(ctx)
	}
	peers := s.Peers()
	if len(peers) == 0 {
		return cannot(moveError("no_servers", "There is no other server on your account."))
	}
	out.Servers = make([]MoveTarget, len(peers))
	var wg sync.WaitGroup
	for i, p := range peers {
		out.Servers[i] = MoveTarget{ID: p.ID, Name: cleanName(p.Name), Platform: p.Platform, Allows: p.RemoteWork && p.NodeID != ""}
		if !out.Servers[i].Allows {
			continue
		}
		s.mu.Lock()
		if known := s.probes[p.ID]; known != nil && known.online && time.Since(known.at) < probeFresh {
			out.Servers[i].Online = true
		}
		s.mu.Unlock()
		if !out.Servers[i].Online {
			wg.Add(1)
			go func() {
				defer crashreport.Recover()
				defer wg.Done()
				out.Servers[i].Online = s.check(ctx, p).online
			}()
		}
	}
	wg.Wait()
	if err := s.Chats.Busy(chat); err != nil {
		return cannot(asMoveError(err))
	}
	out.CanMove = true
	return out, nil
}

// MovingError is the answer to a prompt for a chat that is on its way.
func MovingError(server string) *MoveError {
	return moveError("moving", "This chat is being moved to %s.", server)
}

// MovedError is the answer to anything asked of a chat that is elsewhere now.
func MovedError(to Moved) *MoveError {
	err := moveError("moved", "This chat moved to %s. Open it there.", to.ServerName)
	if to.Pending {
		err = MovingError(to.ServerName)
	}
	err.To = &to
	return err
}

// MoveOptions is what the other server has for the chat.
type MoveOptions struct {
	HasProject     bool       `json:"hasProject"`
	ModelAvailable bool       `json:"modelAvailable"`
	Providers      []Provider `json:"providers"`
}

type moveQuestion struct {
	Project  projectRef `json:"project"`
	Provider string     `json:"provider"`
	Model    string     `json:"model"`
}

func (s *Service) movePeer(serverID string) (cloudauth.Peer, error) {
	if !s.On() {
		return cloudauth.Peer{}, ErrOff
	}
	peer, ok := s.peerByID(serverID)
	switch {
	case !ok || !peerPattern.MatchString(peer.ID):
		return peer, moveError("server_unknown", "That server is not on your account.")
	case !peer.RemoteWork:
		return peer, moveError("refused", "%s does not let your other servers work on it. Turn that on there first.", cleanName(peer.Name))
	case peer.NodeID == "":
		return peer, moveError("refused", "%s has no direct connection to this server.", cleanName(peer.Name))
	}
	return peer, nil
}

// MoveOptions asks a server whether it is ready for the chat.
func (s *Service) MoveOptions(ctx context.Context, chat, serverID string) (*MoveOptions, error) {
	info, err := s.Chats.About(chat)
	if err != nil {
		return nil, err
	}
	if info == nil {
		return nil, errNoChat
	}
	peer, err := s.movePeer(serverID)
	if err != nil {
		return nil, asMoveError(err)
	}
	return s.askOptions(ctx, peer, chat, info, info.Provider, info.Model)
}

func (s *Service) askOptions(ctx context.Context, peer cloudauth.Peer, chat string, info *ChatInfo, provider, model string) (*MoveOptions, error) {
	ask := moveQuestion{Provider: provider, Model: model}
	if !info.Scratch {
		if p, err := s.inspect(ctx, info.Cwd); err == nil {
			ask.Project = s.movingRef(ctx, peer.ID, p)
		}
	}
	var out MoveOptions
	if err := s.do(ctx, peer, chat, "moveCheck", ask, &out); err != nil {
		return nil, asMoveError(err)
	}
	return &out, nil
}

// MoveRequest starts a move. Provider and Model are set when the user picked
// another model for the other server.
type MoveRequest struct {
	ServerID     string `json:"serverId"`
	Provider     string `json:"provider"`
	Model        string `json:"modelId"`
	ConfirmLarge bool   `json:"confirmLarge"`
}

// StartMove begins to move a chat. It returns once the other server has agreed.
func (s *Service) StartMove(ctx context.Context, chat string, req MoveRequest) (*Move, error) {
	info, err := s.Chats.About(chat)
	if err != nil {
		return nil, err
	}
	if info == nil || !idPattern.MatchString(chat) {
		return nil, errNoChat
	}
	if info.Moved != nil {
		return nil, MovedError(*info.Moved)
	}
	peer, err := s.movePeer(req.ServerID)
	if err != nil {
		return nil, asMoveError(err)
	}
	name := cleanName(peer.Name)
	if err := s.Chats.Hold(chat, name); err != nil {
		return nil, asMoveError(err)
	}
	held := false
	defer func() {
		if !held {
			s.Chats.Release(chat)
		}
	}()
	if req.Provider == "" || req.Model == "" {
		req.Provider, req.Model = info.Provider, info.Model
	}
	options, err := s.askOptions(ctx, peer, chat, info, req.Provider, req.Model)
	if err != nil {
		return nil, err
	}
	if !options.ModelAvailable {
		return nil, moveError("model", "%s is not signed in to this chat's model, %s. Pick one that it has, or sign in there first.", name, req.Model)
	}
	moveCtx, cancel := context.WithCancel(context.Background())
	m := &moving{chat: chat, cancel: cancel, ended: make(chan struct{})}
	m.state = Move{ID: randomID(), ServerID: peer.ID, ServerName: name, ChatID: randomID(), State: movePreparing, StartedAt: time.Now().UnixMilli()}
	s.mu.Lock()
	s.moves[chat] = m
	s.mu.Unlock()
	held = true
	s.Chats.Changed(chat)
	go func() {
		defer crashreport.Recover()
		s.runMove(moveCtx, m, peer, info, req, options.HasProject)
	}()
	return m.view(), nil
}

func (s *Service) runMove(ctx context.Context, m *moving, peer cloudauth.Peer, info *ChatInfo, req MoveRequest, hasProject bool) {
	defer close(m.ended)
	defer m.cancel()
	err := s.copyChat(ctx, m, peer, info, req, hasProject)
	if err == nil {
		// From here on the chat is locked on disk. A cancel that came first wins.
		m.mu.Lock()
		if err = context.Cause(ctx); err == nil {
			state := m.state
			m.moved = Moved{SessionID: m.chat, ServerID: state.ServerID, ServerName: state.ServerName, ChatID: state.ChatID, At: time.Now().UnixMilli(), Pending: true}
			if err = s.Chats.Mark(m.chat, &m.moved); err == nil {
				m.state.State = moveFinishing
			}
		}
		m.mu.Unlock()
	}
	if err == nil {
		s.Chats.Changed(m.chat)
		s.finishMove(m)
		return
	}
	slog.Info("remote: a chat was not moved", "chat", m.chat, "server", m.state.ServerName, "error", err)
	s.forgetCopy(m, peer)
	s.Chats.Release(m.chat)
	s.setMove(m, func(v *Move) {
		if v.State = moveCancelled; ctx.Err() == nil {
			why := asMoveError(err)
			v.State, v.Error, v.Code, v.Size = moveFailed, why.Reason, why.Code, why.Size
		}
	})
}

// forgetCopy removes what a move that did not happen left on both servers.
func (s *Service) forgetCopy(m *moving, peer cloudauth.Peer) {
	chat := m.view().ChatID
	m.mu.Lock()
	sha := m.archive
	m.mu.Unlock()
	s.tell(peer, "moveDrop", taskRef{Chat: chat, Sha: sha})
	s.dropSent(chat)
}

// dropSent forgets the code that was sent for a chat, on this side only.
func (s *Service) dropSent(chat string) {
	if dir, err := s.chatDir(chat); err == nil {
		_ = os.RemoveAll(dir)
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	for key := range s.links {
		if strings.HasPrefix(key, chat+"/") {
			delete(s.links, key)
		}
	}
}

// The ways a chat's folder travels.
const (
	codeNone  = ""
	codeGit   = "git"
	codeFiles = "files"
)

// arriving is a chat that is ready to be unpacked on the other server.
type arriving struct {
	Sha      string `json:"sha"`
	Size     int64  `json:"size"`
	From     string `json:"from"` // the chat's id here
	Cwd      string `json:"cwd"`
	Scratch  bool   `json:"scratch,omitempty"`
	Provider string `json:"provider"`
	Model    string `json:"model"`

	Code    string     `json:"code,omitempty"`
	Project projectRef `json:"project"`
	Sub     string     `json:"sub,omitempty"`
	// Upstream is the branch on origin that the chat's branch follows, and
	// UpstreamAt the commit it was last seen at.
	Upstream   string `json:"upstream,omitempty"`
	UpstreamAt string `json:"upstreamAt,omitempty"`
	// New asks for a new branch that starts where the chat's is.
	New bool `json:"new,omitempty"`
}

// movingCode is the project of a chat that is on its way.
type movingCode struct{ ref projectRef }

// copyChat brings a copy of the chat to the other server, which keeps it aside.
func (s *Service) copyChat(ctx context.Context, m *moving, peer cloudauth.Peer, info *ChatInfo, req MoveRequest, hasProject bool) error {
	state := m.view()
	dir := filepath.Join(s.Dir, "remote", "moves", "out-"+state.ID)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	defer os.RemoveAll(dir)
	in := arriving{From: m.chat, Cwd: info.Cwd, Scratch: info.Scratch, Provider: req.Provider, Model: req.Model}
	p, err := s.movingProject(ctx, peer.ID, info, &in)
	if err != nil {
		return err
	}
	items, err := s.Chats.Pack(ctx, m.chat, dir)
	if err != nil {
		return err
	}
	if in.Code == codeFiles {
		items = append(items, Item{Name: "files", Path: p.top})
	}
	// A file that is written to meanwhile spoils the archive.
	archive := filepath.Join(dir, "chat.bundle")
	for try := 1; ; try++ {
		if err = writeArchive(ctx, archive, items); err == nil || try == 3 || ctx.Err() != nil {
			break
		}
	}
	if err != nil {
		return err
	}
	if in.Sha, in.Size, err = fileSha(archive); err != nil {
		return err
	}
	if in.Size > askAbove && !req.ConfirmLarge {
		return &tooLarge{in.Size}
	}
	seen := func(sent, total int64) {
		s.setMove(m, func(v *Move) { v.State, v.SentBytes, v.TotalBytes = moveSending, sent, total })
	}
	m.mu.Lock()
	m.archive = in.Sha
	m.mu.Unlock()
	seen(0, in.Size)
	if err := s.upload(ctx, peer, archive, in.Sha, in.Size, seen); err != nil {
		return unanswered(peer, err)
	}
	opts := SyncOptions{Large: req.ConfirmLarge, seen: seen, moving: &movingCode{in.Project},
		// A project that is there already has nearly all of the history, and
		// giving it a gap would show in the user's own folder. Without an origin
		// there is nowhere to get the rest from later.
		History: hasProject || !p.ref.Shared}
	// The files can change as long as somebody works in the folder by hand, so
	// what arrived is compared with them once more at the end.
	for try := 1; ; try++ {
		if in.Code == codeGit {
			if _, err := s.Sync(ctx, peer.ID, state.ChatID, info.Cwd, opts); err != nil {
				return unanswered(peer, err)
			}
		}
		s.setMove(m, func(v *Move) { v.State = moveUnpacking })
		if err := s.do(ctx, peer, state.ChatID, "movePrepare", in, nil); err != nil {
			return err
		}
		if in.Code != codeGit {
			return nil
		}
		same, err := s.sameAsSent(ctx, peer, state.ChatID, info.Cwd)
		if err != nil || same {
			return err
		}
		if try == 5 {
			return moveError("project", "The files in %s keep changing. Stop what is writing to them, then move the chat again.", p.top)
		}
	}
}

// unanswered marks a transfer that got no answer as such.
func unanswered(peer cloudauth.Peer, err error) error {
	var large *tooLarge
	if isRefused(err) || errors.Is(err, context.Canceled) || errors.As(err, &large) {
		return err
	}
	return offlinef("%s stopped answering: %v", cleanName(peer.Name), err)
}

func (s *Service) sameAsSent(ctx context.Context, peer cloudauth.Peer, chat, cwd string) (bool, error) {
	p, err := s.inspect(ctx, cwd)
	if err == nil {
		err = p.load(ctx)
	}
	if err != nil {
		return false, err
	}
	_, tree, err := s.snapshotHere(ctx, chat, p)
	if err != nil {
		return false, err
	}
	l := s.linkFor(chat, peer)
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.tree == tree && l.head == p.head, nil
}

// movingProject decides how the chat's folder travels.
func (s *Service) movingProject(ctx context.Context, peerID string, info *ChatInfo, in *arriving) (project, error) {
	cannot := func(err error) (project, error) { return project{}, moveError("project", "%s", err) }
	if info.Cwd == "" {
		return project{}, nil
	}
	if !isDir(info.Cwd) {
		if info.Scratch {
			return project{}, nil
		}
		return cannot(fmt.Errorf("the folder of this chat, %s, is no longer there", info.Cwd))
	}
	if info.Scratch {
		in.Code = codeFiles
		return project{top: info.Cwd}, nil
	}
	p, err := s.inspect(ctx, info.Cwd)
	if err != nil {
		return cannot(err)
	}
	if p.ref.Git {
		if err := p.load(ctx); err != nil {
			return cannot(err)
		}
	}
	in.Project = s.movingRef(ctx, peerID, p)
	if p.head == "" {
		// Not a git project, or one without a commit to start a branch from.
		in.Code = codeFiles
		return p, nil
	}
	for name, doing := range map[string]string{"MERGE_HEAD": "merge", "rebase-merge": "rebase", "rebase-apply": "rebase", "CHERRY_PICK_HEAD": "cherry-pick", "REVERT_HEAD": "revert"} {
		at, err := projectGit(ctx, p.top, "rev-parse", "--git-path", name)
		if err != nil {
			continue
		}
		if !filepath.IsAbs(at) {
			at = filepath.Join(p.top, at)
		}
		if _, err := os.Stat(at); err == nil {
			return cannot(fmt.Errorf("a %s is in progress in %s. Finish or abort it first", doing, p.top))
		}
	}
	in.Code = codeGit
	if p.sub != "." {
		in.Sub = filepath.ToSlash(p.sub)
	}
	if ref := p.config["branch."+p.branch+".merge"]; p.branch != "" && p.config["branch."+p.branch+".remote"] == "origin" {
		if name, ok := strings.CutPrefix(ref, "refs/heads/"); ok {
			in.Upstream = name
			in.UpstreamAt, _ = projectGit(ctx, p.top, "rev-parse", "--verify", "-q", "refs/remotes/origin/"+name)
		}
	}
	return p, nil
}

// movingRef names the project so that it is found on a server where it already
// is. That is only a question for one without an origin: it is known there by
// the name that server gave it, if it came from there.
func (s *Service) movingRef(ctx context.Context, peerID string, p project) projectRef {
	ref := p.ref
	if ref.Shared || !ref.Git {
		return ref
	}
	main := p.top
	// A worktree belongs to the same project as the folder it was made from.
	if dir, err := projectGit(ctx, p.top, "rev-parse", "--git-common-dir"); err == nil {
		if dir = filepath.FromSlash(dir); !filepath.IsAbs(dir) {
			dir = filepath.Join(p.top, dir)
		}
		if filepath.Base(dir) == ".git" {
			main = filepath.Dir(dir)
		}
	}
	ref.Key, ref.Name = s.ProjectKey("", main), filepath.Base(main)
	all := map[string]kept{}
	if _, err := readJSON(s.keptPath(), &all); err == nil {
		for key, k := range all {
			if theirs, ok := strings.CutPrefix(key, peerID+"/"); ok && sameDir(k.Dir, main) {
				ref.Key, ref.Yours = theirs, true
			}
		}
	}
	return ref
}

func sameDir(a, b string) bool {
	x, errX := filepath.EvalSymlinks(a)
	y, errY := filepath.EvalSymlinks(b)
	return errX == nil && errY == nil && x == y
}

// main is the project's default branch, at the commit where the chat's branch
// left it. It is nil when that is not known or is the chat's own branch.
func (p *project) main(ctx context.Context) *branchAt {
	name, _ := projectGit(ctx, p.top, "symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD")
	name = strings.TrimPrefix(name, "origin/")
	for _, other := range []string{"main", "master"} {
		if name == "" {
			if _, err := projectGit(ctx, p.top, "rev-parse", "--verify", "-q", "refs/heads/"+other); err == nil {
				name = other
			}
		}
	}
	if name == "" {
		return &branchAt{Commit: p.head}
	}
	if name == p.branch {
		return &branchAt{Name: name, Commit: p.head}
	}
	for _, ref := range []string{"refs/remotes/origin/" + name, "refs/heads/" + name} {
		if at, err := projectGit(ctx, p.top, "merge-base", p.head, ref); err == nil && commitPattern.MatchString(at) {
			return &branchAt{Name: name, Commit: at}
		}
	}
	return &branchAt{Commit: p.head}
}

// moveAnswer is what the other server says about its copy.
type moveAnswer struct {
	// Active is set when the chat is in use there. Otherwise there is no copy
	// any more, and there will not be one.
	Active bool `json:"active"`
}

const (
	moveAsk        = 20 * time.Second
	moveRetryFirst = 3 * time.Second
	moveRetryLast  = 30 * time.Second
)

func (s *Service) askMoved(m *moving, kind string) (moveAnswer, error) {
	var out moveAnswer
	state := m.view()
	peer, ok := s.peerByID(state.ServerID)
	if !ok {
		return out, offlinef("%s is not on your account at the moment", state.ServerName)
	}
	ctx, cancel := context.WithTimeout(context.Background(), moveAsk)
	defer cancel()
	err := s.do(ctx, peer, state.ChatID, kind, taskRef{Chat: state.ChatID}, &out)
	if errors.Is(err, context.DeadlineExceeded) {
		err = offlinef("%s did not answer", state.ServerName)
	}
	return out, err
}

// finishMove repeats the last step until the other server answers. The chat is
// locked here meanwhile, since it may already be in use there.
func (s *Service) finishMove(m *moving) {
	for wait := moveRetryFirst; ; wait = min(2*wait, moveRetryLast) {
		if s.tryFinish(m) {
			return
		}
		time.Sleep(wait)
	}
}

func (s *Service) tryFinish(m *moving) (over bool) {
	m.step.Lock()
	defer m.step.Unlock()
	if m.over() {
		return true
	}
	out, err := s.askMoved(m, "moveActivate")
	if err == nil {
		err = s.settleMove(m, out, moveFailed)
	}
	if err != nil {
		s.setMove(m, func(v *Move) { v.Waiting = asMoveError(err).Reason })
		return false
	}
	return true
}

// settleMove does here what the other server's answer calls for. The caller
// holds step. notThere is the state when there is no copy.
func (s *Service) settleMove(m *moving, out moveAnswer, notThere string) error {
	if out.Active {
		to := m.moved
		to.Pending = false
		if err := s.Chats.Retire(m.chat, to); err != nil {
			return err
		}
		s.dropSent(m.view().ChatID)
		s.closeForwards(func(f *Forward) bool { return f.chat == m.chat })
		s.setMove(m, func(v *Move) { v.State, v.Waiting = moveDone, "" })
		return nil
	}
	if err := s.Chats.Mark(m.chat, nil); err != nil {
		return err
	}
	s.Chats.Release(m.chat)
	s.dropSent(m.view().ChatID)
	s.setMove(m, func(v *Move) {
		if v.State, v.Waiting = notThere, ""; notThere == moveFailed {
			v.Error, v.Code = v.ServerName+" no longer has the copy, so the chat stays here.", "failed"
		}
	})
	return nil
}

// CancelMove stops a move, or clears one that ended. The answer says how it
// ended, since the chat may have moved just before.
func (s *Service) CancelMove(chat string) (*Move, error) {
	m := s.moveOf(chat)
	if m == nil {
		return nil, nil
	}
	m.mu.Lock()
	copying := !slices.Contains([]string{moveFinishing, moveDone, moveFailed, moveCancelled}, m.state.State)
	if copying {
		m.cancel()
	}
	m.mu.Unlock()
	if copying {
		<-m.ended
	}
	if err := s.takeBack(m); err != nil {
		return nil, err
	}
	s.mu.Lock()
	if s.moves[chat] == m {
		delete(s.moves, chat)
	}
	s.mu.Unlock()
	return m.view(), nil
}

// takeBack ends a move that waits for the other server, if that server can say
// how things are.
func (s *Service) takeBack(m *moving) error {
	m.step.Lock()
	defer m.step.Unlock()
	if m.over() {
		return nil
	}
	out, err := s.askMoved(m, "moveDrop")
	if err == nil {
		err = s.settleMove(m, out, moveCancelled)
	}
	if err != nil {
		return asMoveError(err)
	}
	return nil
}

// Unlock makes a chat that moved usable here again, once it is certain that it
// is gone there. With force nobody asks: the user says that it is lost.
func (s *Service) Unlock(chat string, force bool) error {
	info, err := s.Chats.About(chat)
	if err != nil {
		return err
	}
	if info == nil {
		return errNoChat
	}
	if info.Moved == nil {
		return nil
	}
	m := s.moveOf(chat)
	if m == nil {
		// Moved some time ago.
		m = &moving{chat: chat, moved: *info.Moved}
		m.state = Move{ServerID: info.Moved.ServerID, ServerName: info.Moved.ServerName, ChatID: info.Moved.ChatID, State: moveDone}
	}
	m.step.Lock()
	defer m.step.Unlock()
	out, err := s.askMoved(m, "moveDrop")
	switch {
	case err == nil && out.Active:
		if m.view().State == moveFinishing {
			if err := s.settleMove(m, out, ""); err != nil {
				return err
			}
		}
		return moveError("exists", "The chat is still on %s. Open it there.", info.Moved.ServerName)
	case err != nil && !force:
		return asMoveError(err)
	}
	if err := s.Chats.Mark(chat, nil); err != nil {
		return err
	}
	s.Chats.Release(chat)
	s.setMove(m, func(v *Move) { v.State, v.Waiting = moveCancelled, "" })
	s.mu.Lock()
	delete(s.moves, chat)
	s.mu.Unlock()
	s.Chats.Changed(chat)
	return nil
}

// MovedChats lists the chats that went elsewhere and still have a record here.
func (s *Service) MovedChats() ([]Moved, error) { return s.Chats.Marked() }

// resumeMoves goes on with the moves that were in their last step when this
// server stopped.
func (s *Service) resumeMoves() {
	marked, err := s.Chats.Marked()
	if err != nil {
		slog.Error("remote: cannot read which chats moved", "error", err)
		return
	}
	for _, to := range marked {
		if !to.Pending {
			continue
		}
		m := &moving{chat: to.SessionID, moved: to, cancel: func() {}, ended: make(chan struct{})}
		m.state = Move{ID: randomID(), ServerID: to.ServerID, ServerName: to.ServerName, ChatID: to.ChatID, State: moveFinishing, StartedAt: to.At}
		s.mu.Lock()
		s.moves[to.SessionID] = m
		s.mu.Unlock()
		go func() {
			defer crashreport.Recover()
			defer close(m.ended)
			s.finishMove(m)
		}()
	}
}
