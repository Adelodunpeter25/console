package remote

import (
	"cmp"
	"context"
	"encoding/json"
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
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Sessions on other servers, seen from the server whose chat started them. The
// report is fetched, never sent: each prompt is on record here, on disk, and one
// follower for each session asks about its oldest open prompt until it ends.
// The report is saved before the chat is woken, and marked as told once the chat
// has it in its history, so it arrives once, whatever restarts in between.

// awayPrompt is one prompt of a session on another server.
type awayPrompt struct {
	ID string `json:"id"`
	At int64  `json:"at"`
	// State is how it ended. Told says that the chat has that in its history.
	State SessionState `json:"state"`
	Ended bool         `json:"ended"`
	Told  bool         `json:"told"`
	Asked []asked      `json:"asked,omitempty"`
	// GaveUp is set when nobody waits for the result any more, although the
	// session may go on.
	GaveUp bool `json:"gaveUp,omitempty"`
}

// asked is a question the session is waiting with.
type asked struct {
	Question
	Told bool `json:"told"`
}

// awayRecord is what is kept on disk about a session on another server.
type awayRecord struct {
	ID         string       `json:"id"`
	Chat       string       `json:"chat"`
	ServerID   string       `json:"serverId"`
	ServerName string       `json:"serverName"`
	Dir        string       `json:"dir,omitempty"`
	Branch     string       `json:"branch,omitempty"`
	Prompts    []awayPrompt `json:"prompts"`
	// Stop lists the prompts whose stop has not reached that server yet.
	Stop []string `json:"stop,omitempty"`
	// StopAll says that the stop is also for the sessions it started there.
	StopAll bool `json:"stopAll,omitempty"`
	// Title is the start of the first prompt.
	Title string `json:"title,omitempty"`
}

func (r *awayRecord) open() *awayPrompt {
	for i := range r.Prompts {
		if !r.Prompts[i].Ended {
			return &r.Prompts[i]
		}
	}
	return nil
}

func (r *awayRecord) prompt(id string) *awayPrompt {
	for i := range r.Prompts {
		if r.Prompts[i].ID == id {
			return &r.Prompts[i]
		}
	}
	return nil
}

func (r *awayRecord) clone() awayRecord {
	out := *r
	out.Stop = slices.Clone(r.Stop)
	out.Prompts = slices.Clone(r.Prompts)
	for i := range out.Prompts {
		out.Prompts[i].Asked = slices.Clone(out.Prompts[i].Asked)
	}
	return out
}

type away struct {
	mu  sync.Mutex
	rec awayRecord
	// following is set while a goroutine asks about the session.
	following bool
	forgotten bool
	// silent is set while its server cannot be asked.
	silent bool
	// kick makes a follower that waits to try again do so now.
	kick chan struct{}
}

// News is what a chat here hears about a session it started.
type News struct {
	Chat    string
	Session string
	Server  string
	// Ref names the report or the question, for Told.
	Ref   string
	State SessionState
}

func (r *awayRecord) news(id string, state SessionState) News {
	return News{Chat: r.Chat, Session: r.ID, Server: r.ServerName, Ref: r.ID + "/" + id, State: state}
}

func (s *Service) awayPath(id string) string {
	return filepath.Join(s.Dir, "remote", "sessions", "out", id+".json")
}

func (s *Service) awayOf(id string) *away {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.away[id]
}

// change edits the record, on disk first: what could not be saved did not
// happen.
func (s *Service) change(a *away, edit func(*awayRecord)) (awayRecord, error) {
	before := a.child()
	rec, err := s.save(a, edit)
	if err == nil && a.child() != before {
		s.Chats.ChildrenChanged(rec.Chat)
	}
	return rec, err
}

func (s *Service) save(a *away, edit func(*awayRecord)) (awayRecord, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	next := a.rec.clone()
	edit(&next)
	if len(next.Prompts) > maxPrompts {
		// The oldest ones go, once nobody waits for them.
		extra := len(next.Prompts) - maxPrompts
		next.Prompts = slices.DeleteFunc(next.Prompts, func(p awayPrompt) bool {
			if extra > 0 && p.Ended && p.Told {
				extra--
				return true
			}
			return false
		})
	}
	if a.forgotten {
		return next, errForgotten
	}
	if err := utils.WriteJSON(s.awayPath(next.ID), next); err != nil {
		return a.rec.clone(), err
	}
	a.rec = next
	return next.clone(), nil
}

var errForgotten = errors.New("the chat that started this session was deleted")

// resumeSessions goes on following what was open when this server stopped, and
// hands over what the chats had not read yet.
func (s *Service) resumeSessions() {
	records, _ := filepath.Glob(s.awayPath("*"))
	for _, path := range records {
		var rec awayRecord
		if ok, err := readJSON(path, &rec); err != nil || !ok || rec.ID != strings.TrimSuffix(filepath.Base(path), ".json") {
			slog.Warn("remote: cannot read a session on another server", "path", path, "error", err)
			continue
		}
		if chat, err := s.Chats.About(rec.Chat); err == nil && chat == nil {
			_ = os.Remove(path) // deleted for good
			continue
		}
		a := &away{rec: rec, kick: make(chan struct{}, 1)}
		s.mu.Lock()
		s.away[rec.ID] = a
		s.mu.Unlock()
		for _, p := range rec.Prompts {
			if p.Told {
				continue
			}
			s.Sessions.Following(rec.news(p.ID, SessionState{}))
			if p.Ended {
				s.Sessions.Heard(rec.news(p.ID, p.State))
				continue
			}
			for _, q := range p.Asked {
				if !q.Told {
					s.Sessions.Asked(rec.news(q.ID, SessionState{}), q.Question)
				}
			}
		}
		s.follow(a)
	}
}

// SessionRequest is a chat's wish for a session on another server.
type SessionRequest struct {
	Chat     string
	Prompt   SessionPrompt
	Provider string
	Model    string
	Mode     string
	Thinking string
	// Inherited says that Thinking is the chat's own, not asked for.
	Inherited bool
	// Large says that the user agreed to a very large transfer.
	Large bool
	// Level is how many sessions deep the new one is, itself included.
	Level int
	// AutoSettleDays settles it there after that many days without activity.
	AutoSettleDays int
}

// AwaySession is a session on another server as the agent sees it.
type AwaySession struct {
	ID     string `json:"id"`
	Server string `json:"server"`
	Dir    string `json:"cwd,omitempty"`
	Branch string `json:"branch,omitempty"`
	Model  string `json:"model,omitempty"`
	// Unsure is set when the connection dropped before the other server
	// confirmed. The chat hears how it turned out.
	Unsure bool `json:"-"`
}

// StartSession makes a session on another server that works on a copy of the
// chat's project, and follows it.
func (s *Service) StartSession(ctx context.Context, server string, req SessionRequest) (*AwaySession, error) {
	peer, err := s.find(ctx, server)
	if err != nil {
		return nil, err
	}
	name := cleanName(peer.Name)
	info, err := s.Chats.About(req.Chat)
	if err != nil {
		return nil, err
	}
	if info == nil {
		return nil, errNoChat
	}
	id := randomID()
	options, err := s.askOptions(ctx, peer, id, info, req.Provider, req.Model)
	if err != nil {
		return nil, err
	}
	if !options.ModelAvailable {
		return nil, refusedf("%s is not signed in to %s, or does not have %s. Pass a provider and model that it has: %s", name, req.Provider, req.Model, options.names())
	}
	in := sessionStart{Prompt: req.Prompt, Mode: req.Mode, Thinking: req.Thinking, Inherited: req.Inherited, Level: req.Level, AutoSettleDays: req.AutoSettleDays,
		arriving: arriving{From: req.Chat, Provider: req.Provider, Model: req.Model}}
	in.Prompt.ID, in.Prompt.Mode = randomID(), req.Mode
	defer func() {
		if err != nil {
			s.Forget(id)
		}
	}()
	if err = s.sendProject(ctx, peer, id, info, options.HasProject, req.Large, &in.arriving); err != nil {
		return nil, err
	}

	rec := awayRecord{ID: id, Chat: req.Chat, ServerID: peer.ID, ServerName: name, Title: clip(req.Prompt.Text, 80), Prompts: []awayPrompt{{ID: in.Prompt.ID, At: time.Now().UnixMilli()}}}
	a := &away{rec: rec, kick: make(chan struct{}, 1)}
	// On record before that server is asked, so that no session runs there that
	// this one has forgotten.
	if _, err = s.change(a, func(*awayRecord) {}); err != nil {
		return nil, err
	}
	s.mu.Lock()
	s.away[id] = a
	s.mu.Unlock()
	s.Chats.ChildrenChanged(req.Chat)

	var out sessionStarted
	err = s.do(ctx, peer, id, "sessionStart", in, &out)
	unsure := false
	if err != nil {
		if unsure = s.mayRun(peer, id, err); !unsure {
			s.forgetAway(a)
			s.Chats.ChildrenChanged(req.Chat)
			return nil, err
		}
	}
	if ctx.Err() != nil {
		// Whoever asked is gone, so nobody waits for this session.
		cause := context.Cause(ctx)
		if _, saveErr := s.change(a, func(r *awayRecord) {
			r.stopAll()
			// A Stop all may have ended it before that server had it.
			r.oweStop(in.Prompt.ID)
		}); saveErr != nil {
			slog.Warn("remote: could not save a stop", "session", id, "error", saveErr)
		}
		s.follow(a)
		// Its files stay on record there until it is certain that it stopped.
		err = nil
		return nil, cause
	}
	err = nil
	saved, saveErr := s.change(a, func(r *awayRecord) { r.Dir, r.Branch = out.Dir, out.Branch })
	if saveErr != nil {
		slog.Warn("remote: could not save where a session is", "session", id, "error", saveErr)
	}
	if p := saved.prompt(in.Prompt.ID); p != nil && !p.Ended {
		s.Sessions.Following(saved.news(in.Prompt.ID, SessionState{}))
	}
	s.follow(a)
	return &AwaySession{ID: id, Server: name, Dir: out.Dir, Branch: out.Branch, Model: req.Model, Unsure: unsure}, nil
}

// mayRun reports whether a request that failed may have done its work there all
// the same. Only that server knows, so it is asked once.
func (s *Service) mayRun(peer cloudauth.Peer, id string, err error) bool {
	if errors.Is(err, ErrOff) || !isRefused(err) || isOffline(err) {
		return true
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*probeTimeout)
	defer cancel()
	var state SessionState
	err = s.exchange(ctx, peer, "sessionWait", sessionAsk{Chat: id}, &state, nil, 0, nil)
	if isRefused(err) && !isOffline(err) {
		return false
	}
	return err != nil || state.State != SessionGone
}

// forgetAway forgets one session that never started.
func (s *Service) forgetAway(a *away) {
	a.mu.Lock()
	a.forgotten = true
	id := a.rec.ID
	a.mu.Unlock()
	s.mu.Lock()
	delete(s.away, id)
	s.mu.Unlock()
	if err := removeFile(s.awayPath(id)); err != nil {
		slog.Warn("remote: could not forget a session", "session", id, "error", err)
	}
}

// names lists what a server can use, for an agent to pick from.
func (o *MoveOptions) names() string {
	var out []string
	for _, p := range o.Providers {
		models := make([]string, 0, 12)
		for _, m := range p.Models {
			if len(models) == cap(models) {
				models = append(models, "…")
				break
			}
			models = append(models, m.ID)
		}
		out = append(out, p.Name+" ("+strings.Join(models, ", ")+")")
	}
	if len(out) == 0 {
		return "it is not signed in to any, which the user has to do there first"
	}
	return strings.Join(out, "; ")
}

// sendProject sends the chat's project for a session of its own there.
func (s *Service) sendProject(ctx context.Context, peer cloudauth.Peer, id string, info *ChatInfo, hasProject, large bool, in *arriving) error {
	if info.Scratch || info.Cwd == "" {
		return nil
	}
	p, err := s.movingProject(ctx, peer.ID, info, in)
	if err != nil {
		return err
	}
	in.New, in.Upstream, in.UpstreamAt = true, "", ""
	opts := SyncOptions{Large: large}
	if in.Code == codeGit {
		// The user's own copy there must not get a gap in its history.
		opts.moving, opts.History = &movingCode{in.Project}, hasProject || !p.ref.Shared
	} else {
		in.Project = p.ref
	}
	_, err = s.Sync(ctx, peer.ID, id, info.Cwd, opts)
	var size *tooLarge
	if errors.As(err, &size) {
		return refusedf("sending this project to %s means a transfer of %s. Ask the user first; if they agree, pass confirm_large: true", cleanName(peer.Name), utils.HumanBytes(int(size.size)))
	}
	return err
}

// stopAll ends every open prompt here and owes that server a stop for each.
func (r *awayRecord) stopAll() (ids []string) {
	for i := range r.Prompts {
		if p := &r.Prompts[i]; !p.Ended {
			p.Ended, p.Told, p.State = true, true, SessionState{State: SessionStopped}
			ids = append(ids, p.ID)
		}
	}
	r.Stop = append(r.Stop, ids...)
	return ids
}

func (r *awayRecord) oweStop(id string) {
	if !slices.Contains(r.Stop, id) {
		r.Stop = append(r.Stop, id)
	}
}

func (r *awayRecord) stopSent(ids []string) {
	r.Stop = slices.DeleteFunc(r.Stop, func(id string) bool { return slices.Contains(ids, id) })
	r.StopAll = r.StopAll && len(r.Stop) > 0
}

// StopAll stops every session that the chat has at work on other servers, with
// the ones those started, and returns their ids. The chat hears that they were
// stopped, and a server that is away is told when it is back.
func (s *Service) StopAll(chat string) []string {
	var out []string
	for _, a := range s.awaysOf(chat) {
		var stopped, questions []string
		rec, err := s.change(a, func(r *awayRecord) {
			for i := range r.Prompts {
				p := &r.Prompts[i]
				if p.Ended {
					continue
				}
				for _, q := range p.Asked {
					questions = append(questions, q.ID)
				}
				p.Asked, p.Ended = nil, true
				p.State = SessionState{State: SessionStopped, Error: "The user stopped it, along with every session at work for this chat."}
				stopped = append(stopped, p.ID)
			}
			for _, id := range stopped {
				r.oweStop(id)
			}
			// Nobody waits for these, but something may still be at work there.
			if n := len(r.Prompts); n > 0 && (r.Prompts[n-1].GaveUp || r.Prompts[n-1].State.State == SessionStopped) {
				r.oweStop(r.Prompts[n-1].ID)
			}
			r.StopAll = len(r.Stop) > 0
		})
		if err != nil {
			slog.Warn("remote: could not save a stop", "chat", chat, "error", err)
			continue
		}
		if len(rec.Stop) == 0 {
			continue
		}
		for _, id := range questions {
			s.Sessions.Dropped(rec.news(id, SessionState{}))
		}
		for _, id := range stopped {
			s.Sessions.Heard(rec.news(id, rec.prompt(id).State))
		}
		s.follow(a)
		if len(stopped) > 0 {
			out = append(out, rec.ID)
		}
	}
	return out
}

// AwayChild is a session on another server in the list of those a chat started.
type AwayChild struct {
	ID, Chat, Server, Title, Branch, State, LastReport string
	// Offline is set while its server cannot be asked, so State is the last one
	// known.
	Offline bool
	since   int64
}

func (a *away) child() AwayChild {
	a.mu.Lock()
	defer a.mu.Unlock()
	rec := &a.rec
	child := AwayChild{ID: rec.ID, Chat: rec.Chat, Server: rec.ServerName, Title: rec.Title, Branch: rec.Branch, State: "idle"}
	for i, p := range rec.Prompts {
		if i == 0 {
			child.since = p.At
		}
		if p.GaveUp {
			child.State = "unknown"
		}
		if !p.Ended || p.GaveUp {
			continue
		}
		if child.LastReport = p.State.Reply; child.LastReport == "" {
			child.LastReport = p.State.Error
		}
		switch p.State.State {
		case SessionDone:
			child.State = "finished"
		case SessionStopped:
			child.State = "stopped"
		default:
			child.State = "failed"
		}
	}
	if open := rec.open(); open != nil {
		child.State, child.Offline = "running", a.silent
		if len(open.Asked) > 0 {
			child.State = "waiting"
		}
	}
	return child
}

// setSilent notes whether the session's server can be asked at the moment.
func (s *Service) setSilent(a *away, silent bool) {
	before := a.child()
	a.mu.Lock()
	a.silent = silent
	a.mu.Unlock()
	if after := a.child(); after != before {
		s.Chats.ChildrenChanged(after.Chat)
	}
}

// AwaySessions lists the sessions that these chats started on other servers,
// oldest first.
func (s *Service) AwaySessions(chats ...string) []AwayChild {
	var out []AwayChild
	for _, chat := range chats {
		for _, a := range s.awaysOf(chat) {
			out = append(out, a.child())
		}
	}
	slices.SortFunc(out, func(a, b AwayChild) int { return cmp.Compare(a.since, b.since) })
	return out
}

// Elsewhere reports whether a session is one that a chat here started on another
// server, and which.
func (s *Service) Elsewhere(id string) (chat, server string, ok bool) {
	a := s.awayOf(id)
	if a == nil {
		return "", "", false
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.rec.Chat, a.rec.ServerName, true
}

func (s *Service) awayPeer(rec awayRecord) (cloudauth.Peer, error) {
	if !s.On() {
		return cloudauth.Peer{}, ErrOff
	}
	peer, ok := s.peerByID(rec.ServerID)
	switch {
	case ok && peer.NodeID != "":
		return peer, nil
	case ok || len(s.Peers()) == 0:
		return peer, offlinef("%s cannot be reached at the moment", rec.ServerName)
	}
	return peer, refusedf("%s is not on this account any more", rec.ServerName)
}

// ask puts one question to the session's server, for a while if it does not
// answer. sent reports whether it may have arrived.
func (s *Service) ask(ctx context.Context, a *away, op string, in sessionAsk, out any) (sent bool, err error) {
	a.mu.Lock()
	rec := a.rec.clone()
	a.mu.Unlock()
	in.Chat = rec.ID
	peer, err := s.awayPeer(rec)
	if err != nil {
		return false, err
	}
	if err := s.reach(ctx, peer); err != nil {
		return false, err
	}
	for begun := time.Now(); ; {
		err := s.exchange(ctx, peer, op, in, out, nil, 0, nil)
		switch {
		case err == nil:
			s.heardFrom(peer)
			return true, nil
		case isRefused(err):
			return false, refusedf("%s: %s", rec.ServerName, err)
		case ctx.Err() != nil:
			return true, context.Cause(ctx)
		case time.Since(begun) > startTries:
			return true, offlinef("%s stopped answering (%v)", rec.ServerName, err)
		}
		if err := sleep(ctx, retryEvery); err != nil {
			return true, err
		}
	}
}

// PromptSession sends a follow-up. The chat hears the result as it does for the
// first prompt. unsure is set when the connection dropped before that server
// confirmed.
func (s *Service) PromptSession(ctx context.Context, id string, p SessionPrompt) (unsure bool, err error) {
	a := s.awayOf(id)
	if a == nil {
		return false, errNoChat
	}
	if err := s.sendStops(ctx, a); err != nil {
		return false, fmt.Errorf("not sent, because an earlier stop has not arrived there yet: %w", err)
	}
	p.ID = randomID()
	rec, err := s.change(a, func(r *awayRecord) {
		r.Prompts = append(r.Prompts, awayPrompt{ID: p.ID, At: time.Now().UnixMilli()})
	})
	if err != nil {
		return false, err
	}
	s.Sessions.Following(rec.news(p.ID, SessionState{}))
	sent, err := s.ask(ctx, a, "sessionPrompt", sessionAsk{Prompt: &p}, nil)
	switch {
	case err == nil:
	case ctx.Err() != nil && sent:
		if stopErr := s.endPrompts(a, true, p.ID); stopErr != nil {
			slog.Warn("remote: could not save a stop", "session", id, "error", stopErr)
		}
		s.follow(a)
		return false, err
	case sent:
		unsure = true
	default:
		if dropErr := s.endPrompts(a, false, p.ID); dropErr != nil {
			slog.Warn("remote: could not forget a prompt", "session", id, "error", dropErr)
		}
		return false, err
	}
	s.follow(a)
	return unsure, nil
}

// endPrompts ends prompts without a report. With stop, that server is told;
// without, it never had them.
func (s *Service) endPrompts(a *away, stop bool, ids ...string) error {
	rec, err := s.change(a, func(r *awayRecord) {
		for _, id := range ids {
			if !stop {
				r.Prompts = slices.DeleteFunc(r.Prompts, func(p awayPrompt) bool { return p.ID == id })
			} else if p := r.prompt(id); p != nil {
				if !p.Ended {
					p.Ended, p.State = true, SessionState{State: SessionStopped}
				}
				p.Told = true
				r.oweStop(id)
			}
		}
	})
	if err != nil {
		return err
	}
	for _, id := range ids {
		s.Sessions.Dropped(rec.news(id, SessionState{}))
	}
	return nil
}

// StopSession stops what the chat started in the session. When that server is
// away the stop is kept and sent later, and sent is false.
func (s *Service) StopSession(ctx context.Context, id string) (sent bool, err error) {
	a := s.awayOf(id)
	if a == nil {
		return false, errNoChat
	}
	var stopped []string
	var questions []string
	rec, err := s.change(a, func(r *awayRecord) {
		for _, p := range r.Prompts {
			for _, q := range p.Asked {
				if !p.Ended {
					questions = append(questions, q.ID)
				}
			}
		}
		stopped = r.stopAll()
	})
	if err != nil {
		return false, err
	}
	if len(stopped) == 0 && len(rec.Stop) == 0 {
		return false, refusedf("session %q has no active run", id)
	}
	for _, ref := range append(stopped, questions...) {
		s.Sessions.Dropped(rec.news(ref, SessionState{}))
	}
	ctx, cancel := context.WithTimeout(ctx, 2*probeTimeout)
	defer cancel()
	err = s.sendStops(ctx, a)
	s.follow(a)
	return err == nil, nil
}

func (s *Service) sendStops(ctx context.Context, a *away) error {
	a.mu.Lock()
	stops, all := slices.Clone(a.rec.Stop), a.rec.StopAll
	a.mu.Unlock()
	if len(stops) == 0 {
		return nil
	}
	if _, err := s.ask(ctx, a, "sessionStop", sessionAsk{IDs: stops, All: all}, nil); err != nil {
		return err
	}
	_, err := s.change(a, func(r *awayRecord) {
		r.stopSent(stops)
	})
	return err
}

// AnswerSession answers a question the session is waiting with.
func (s *Service) AnswerSession(ctx context.Context, id string, answer SessionAnswer) error {
	a := s.awayOf(id)
	if a == nil {
		return errNoChat
	}
	_, err := s.ask(ctx, a, "sessionAnswer", sessionAsk{Answer: &answer}, nil)
	return err
}

// ReadSession reads the session's transcript.
func (s *Service) ReadSession(ctx context.Context, id string, limit, before int64) (json.RawMessage, error) {
	a := s.awayOf(id)
	if a == nil {
		return nil, errNoChat
	}
	var out json.RawMessage
	_, err := s.ask(ctx, a, "sessionRead", sessionAsk{Limit: limit, Before: before}, &out)
	return out, err
}

// WatchSession says how the latest prompt stands. One whose result was given up
// on, or that the user stopped waiting for, is followed again.
func (s *Service) WatchSession(id string) (SessionState, error) {
	a := s.awayOf(id)
	if a == nil {
		return SessionState{}, errNoChat
	}
	again := ""
	rec, err := s.change(a, func(r *awayRecord) {
		if len(r.Prompts) == 0 || r.open() != nil {
			return
		}
		if p := &r.Prompts[len(r.Prompts)-1]; p.GaveUp {
			*p = awayPrompt{ID: p.ID, At: p.At}
			again = p.ID
		}
	})
	if err != nil {
		return SessionState{}, err
	}
	if again != "" {
		s.Sessions.Following(rec.news(again, SessionState{}))
		s.follow(a)
	}
	if len(rec.Prompts) == 0 || rec.open() != nil {
		return SessionState{State: SessionRunning}, nil
	}
	return rec.Prompts[len(rec.Prompts)-1].State, nil
}

// SessionsElsewhere lists the chat's sessions that are still at work.
func (s *Service) SessionsElsewhere(chat string) string {
	var lines []string
	for _, a := range s.awaysOf(chat) {
		a.mu.Lock()
		if a.rec.open() != nil {
			lines = append(lines, fmt.Sprintf("%s on %q", a.rec.ID, a.rec.ServerName))
		}
		a.mu.Unlock()
	}
	slices.Sort(lines)
	return strings.Join(lines, ", ")
}

func (s *Service) awaysOf(chat string) []*away {
	s.mu.Lock()
	all := make([]*away, 0, len(s.away))
	for _, a := range s.away {
		all = append(all, a)
	}
	s.mu.Unlock()
	return slices.DeleteFunc(all, func(a *away) bool {
		a.mu.Lock()
		defer a.mu.Unlock()
		return a.rec.Chat != chat
	})
}

// Told records that the chat has a report or a question in its history, so that
// it never gets it again.
func (s *Service) Told(ref string) error {
	id, item, _ := strings.Cut(ref, "/")
	a := s.awayOf(id)
	if a == nil {
		return nil
	}
	_, err := s.change(a, func(r *awayRecord) {
		for i := range r.Prompts {
			p := &r.Prompts[i]
			if p.ID == item {
				p.Told = true
			}
			for j := range p.Asked {
				if p.Asked[j].ID == item {
					p.Asked[j].Told = true
				}
			}
		}
	})
	return err
}

// Unfollow stops waiting for a prompt. The session goes on, and WatchSession
// follows it again. While this server shuts down it does nothing, so that the
// next start goes on waiting.
func (s *Service) Unfollow(ref string) {
	id, item, _ := strings.Cut(ref, "/")
	a := s.awayOf(id)
	if a == nil || s.Closing() {
		return
	}
	_, err := s.change(a, func(r *awayRecord) {
		if p := r.prompt(item); p != nil && !p.Ended {
			p.Ended, p.Told, p.GaveUp = true, true, true
			p.State = SessionState{State: SessionRunning}
		}
	})
	if err != nil {
		slog.Warn("remote: could not save that nobody waits for a session", "session", id, "error", err)
	}
}

// forgetSessions drops what is kept for a chat that was deleted for good. Its
// sessions on other servers stay there.
func (s *Service) forgetSessions(chat string) {
	for _, a := range s.awaysOf(chat) {
		a.mu.Lock()
		id := a.rec.ID
		a.mu.Unlock()
		s.forgetAway(a)
		s.dropSent(id)
	}
}

const (
	followFirst = 2 * time.Second
	followLast  = 5 * time.Minute
	// refusedFor is how long a server has to keep refusing before that counts as
	// its answer: one that has just started may not know its account yet.
	refusedFor = 2 * time.Minute
	offCheck   = 5 * time.Second
)

// follow makes sure that somebody asks about the session as long as there is
// something open, and tries again now if it was waiting to.
func (s *Service) follow(a *away) {
	select {
	case a.kick <- struct{}{}:
	default:
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.following || a.forgotten {
		return
	}
	a.following = true
	go func() {
		defer crashreport.Recover()
		s.keepAsking(a)
	}()
}

func (s *Service) keepAsking(a *away) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	go func() {
		select {
		case <-s.closing:
			cancel()
		case <-ctx.Done():
		}
	}()
	wait := followFirst
	var refused time.Time
	for {
		a.mu.Lock()
		if a.forgotten || ctx.Err() != nil || len(a.rec.Stop) == 0 && a.rec.open() == nil {
			a.following = false
			a.mu.Unlock()
			return
		}
		a.mu.Unlock()
		err := s.askOnce(ctx, a)
		if ctx.Err() == nil {
			s.setSilent(a, err != nil && (!isRefused(err) || isOffline(err) || errors.Is(err, ErrOff)))
		}
		pause := wait
		switch {
		case err == nil:
			wait, refused = followFirst, time.Time{}
			continue
		case errors.Is(err, ErrOff):
			// Nothing is given up while the feature is off here.
			refused, pause, wait = time.Time{}, offCheck, followFirst
		case isRefused(err) && !isOffline(err):
			if refused.IsZero() {
				refused = time.Now()
			}
			if time.Since(refused) >= refusedFor {
				if err := s.giveUp(a, err); err == nil {
					refused = time.Time{}
					continue
				}
			}
			wait = min(2*wait, followLast)
		default:
			refused = time.Time{}
			wait = min(2*wait, followLast)
		}
		timer := time.NewTimer(pause)
		select {
		case <-timer.C:
		case <-a.kick:
			wait = followFirst
		case <-ctx.Done():
		}
		timer.Stop()
	}
}

// askOnce delivers what is owed and asks about the oldest open prompt once.
func (s *Service) askOnce(ctx context.Context, a *away) error {
	a.mu.Lock()
	rec, silent := a.rec.clone(), a.silent
	a.mu.Unlock()
	peer, err := s.awayPeer(rec)
	if isRefused(err) && !isOffline(err) && err != ErrOff {
		s.Refresh(ctx)
		peer, err = s.awayPeer(rec)
	}
	if err != nil {
		return err
	}
	if silent {
		// The question below can stay open for a while, so say now that it is back.
		if err := s.reach(ctx, peer); err != nil {
			return err
		}
		s.setSilent(a, false)
	}
	if len(rec.Stop) > 0 {
		if err := s.exchange(ctx, peer, "sessionStop", sessionAsk{Chat: rec.ID, IDs: rec.Stop, All: rec.StopAll}, nil, nil, 0, nil); err != nil {
			return err
		}
		if _, err := s.change(a, func(r *awayRecord) {
			r.stopSent(rec.Stop)
		}); err != nil {
			return err
		}
	}
	open := rec.open()
	if open == nil {
		return nil
	}
	seen := make([]string, len(open.Asked))
	for i, q := range open.Asked {
		seen[i] = q.ID
	}
	var state SessionState
	if err := s.exchange(ctx, peer, "sessionWait", sessionAsk{Chat: rec.ID, ID: open.ID, Seen: seen}, &state, nil, 0, nil); err != nil {
		return err
	}
	s.heardFrom(peer)
	return s.takeIn(a, open.ID, state)
}

// takeIn saves what the other server said about a prompt, and then tells the chat.
func (s *Service) takeIn(a *away, id string, state SessionState) error {
	var fresh []Question
	var gone []string
	ended := false
	rec, err := s.change(a, func(r *awayRecord) {
		p := r.prompt(id)
		if p == nil || p.Ended {
			return // stopped here meanwhile
		}
		still := func(id string) bool {
			return !state.over() && slices.ContainsFunc(state.Questions, func(q Question) bool { return q.ID == id })
		}
		for _, q := range p.Asked {
			if !still(q.ID) {
				gone = append(gone, q.ID)
			}
		}
		p.Asked = slices.DeleteFunc(p.Asked, func(q asked) bool { return !still(q.ID) })
		if state.over() {
			ended = true
			p.Ended, p.State = true, state
			p.State.Questions = nil
			return
		}
		for _, q := range state.Questions {
			if !slices.ContainsFunc(p.Asked, func(old asked) bool { return old.ID == q.ID }) {
				p.Asked = append(p.Asked, asked{Question: q})
				fresh = append(fresh, q)
			}
		}
	})
	if err != nil {
		return err
	}
	for _, q := range gone {
		s.Sessions.Dropped(rec.news(q, SessionState{}))
	}
	for _, q := range fresh {
		s.Sessions.Asked(rec.news(q.ID, SessionState{}), q)
	}
	if ended {
		s.Sessions.Heard(rec.news(id, rec.prompt(id).State))
	}
	return nil
}

// giveUp ends what is open because the other server keeps refusing. The session
// itself may go on there.
func (s *Service) giveUp(a *away, why error) error {
	var lost, questions []string
	rec, err := s.change(a, func(r *awayRecord) {
		r.Stop, r.StopAll = nil, false
		for i := range r.Prompts {
			if p := &r.Prompts[i]; !p.Ended {
				for _, q := range p.Asked {
					questions = append(questions, q.ID)
				}
				p.Asked = nil
				p.Ended, p.GaveUp = true, true
				p.State = SessionState{State: SessionFailed, Error: fmt.Sprintf("%s no longer tells this server about the session: %s. It may still be there. Once that is settled, console.session.wait({session_id: %q}) asks for the result again.", r.ServerName, why, r.ID)}
				lost = append(lost, p.ID)
			}
		}
	})
	if err != nil {
		return err
	}
	for _, q := range questions {
		s.Sessions.Dropped(rec.news(q, SessionState{}))
	}
	for _, id := range lost {
		s.Sessions.Heard(rec.news(id, rec.prompt(id).State))
	}
	return nil
}
