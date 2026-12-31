// Sessions that a chat on one server starts on another: what the server they run
// on does for the other one, and how a report reaches the chat that waits here.
package run

import (
	"cmp"
	"context"
	stdjson "encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/roles"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// awayReports are the reports from other servers on their way into a chat.
type awayReports struct {
	mu sync.Mutex
	// work is the background work that stands for each report or question.
	work map[string]string
	// carried are what a chat's running turn has taken but not saved yet, and
	// returned those that a turn has given back before.
	carried  map[string][]background.Work
	returned map[string]bool
}

type remoteSessions struct {
	s        *Service
	projects *projectssvc.ProjectService
}

// RemoteSessions is Console's side of sessions started from one server on
// another.
func (s *Service) RemoteSessions(projects *projectssvc.ProjectService) remote.Sessions {
	return remoteSessions{s, projects}
}

func (r remoteSessions) Create(ctx context.Context, c remote.NewSession) error {
	header, err := r.s.sessions.HeaderIncludingDeleted(c.Chat)
	if err != nil || header != nil {
		return err
	}
	opts := types.CreateSessionOptions{
		ID: c.Chat, Cwd: c.Cwd, ProjectNull: c.Cwd == "", ModelID: c.Model, Provider: c.Provider,
		ApprovalMode: string(permissions.Normalize(c.Mode)), AutoSettleDays: max(c.AutoSettleDays, 0),
	}
	if c.Thinking != "" {
		switch err := roles.ValidateLevel(r.s.resolveModel(ctx, c.Provider, c.Model), c.Thinking); {
		case err == nil:
			opts.ThinkingLevel = &c.Thinking
		case !c.Inherited:
			return err
		}
	}
	if c.Project != "" {
		info, err := r.projects.GetByDir(c.Project)
		if err != nil {
			info, err = r.projects.Create(projectssvc.CreateProjectOptions{Name: filepath.Base(c.Project), Dir: c.Project})
		}
		if err != nil {
			return err
		}
		opts.ProjectID = &info.ID
	}
	if c.Tree != nil {
		opts.ResolvedWorktree = &types.SessionWorktree{Path: c.Tree.Path, Branch: c.Tree.Branch, Repo: c.Tree.Repo}
	}
	_, err = r.s.sessions.Create(opts)
	return err
}

func (r remoteSessions) Prompt(chat string, p remote.SessionPrompt) (queued bool, err error) {
	header, err := r.s.sessions.Header(chat)
	if err != nil {
		return false, err
	}
	if header == nil {
		return false, errors.New("that session was deleted there")
	}
	if err := outranks(header, p.Mode); err != nil {
		return false, err
	}
	if p.Model != "" {
		provider := cmp.Or(p.Provider, header.Provider)
		if _, has := (movableChats{s: r.s}).Providers(context.Background(), provider, p.Model); !has {
			return false, fmt.Errorf("that server is not signed in to %s, or does not have %s", provider, p.Model)
		}
	}
	_, _, err = r.s.sendOnce(chat, p.ID, func(*clientSend) error {
		var err error
		queued, err = r.s.deliverPrompt(chat, Prompt{
			Text: p.Text, Source: p.Source, SourceProvider: p.SourceProvider, SenderSessionID: p.From,
			ModelID: p.Model, Provider: p.Provider, Thinking: p.Thinking, ClientMessageID: p.ID,
		})
		return err
	})
	return queued, err
}

// senderServer is the server that the chat which sent dto is on, or "" for this
// one. Only the chat that started a session here can write to it from another.
func (s *Service) senderServer(sessionID string, dto Prompt) string {
	if s.remote == nil || dto.SenderSessionID == "" {
		return ""
	}
	if from, server := s.remote.StarterOf(sessionID); from == dto.SenderSessionID {
		return server
	}
	return ""
}

// outranks refuses a chat in plan mode that would use a session with more
// permission than it has itself.
func outranks(header *types.SessionHeader, mode string) error {
	if permissions.Normalize(mode) == permissions.PlanMode && permissions.Normalize(header.ApprovalMode) == permissions.FullAccess {
		return errors.New("that session has Full Access, and a chat in plan mode cannot give it work. Call await requestFullAccess('short reason') if the user asked you to do the work")
	}
	return nil
}

func (r remoteSessions) State(chat, prompt string) (remote.SessionState, error) {
	s := r.s
	header, err := s.sessions.Header(chat)
	if err != nil {
		return remote.SessionState{}, err
	}
	if lock := s.moveLock(chat); lock != nil && header == nil {
		return remote.SessionState{State: remote.SessionGone, Error: lock.Error()}, nil
	}
	if header == nil {
		return remote.SessionState{State: remote.SessionGone, Error: "That session was deleted there."}, nil
	}
	running := func() (remote.SessionState, error) {
		return remote.SessionState{State: remote.SessionRunning, Questions: r.questions(chat)}, nil
	}
	// Read first: what ends after this is still found below.
	active := s.IsActive(chat)
	if latest, ok := s.latestPrompts.Load(chat); active && ok && latest == prompt {
		return running()
	}
	queue, err := s.sessions.ListQueuedPrompts(chat)
	if err != nil {
		return remote.SessionState{}, err
	}
	if slices.ContainsFunc(queue, func(q types.QueuedPrompt) bool { return q.ClientMessageID == prompt }) {
		return remote.SessionState{State: remote.SessionQueued, Questions: r.questions(chat)}, nil
	}
	out, superseded, found, err := s.promptResult(chat, prompt)
	switch {
	case err != nil:
		return out, err
	case !found:
		return remote.SessionState{State: remote.SessionLost, Error: "The prompt did not get to run there."}, nil
	case !superseded && (active || s.goesOn(chat, true)):
		return running()
	}
	out.Reply, out.Error = s.redactForRemote(out.Reply), s.redactForRemote(out.Error)
	return out, nil
}

func (s *Service) redactForRemote(text string) string { return (&remoteRunner{s: s}).redact(text) }

// goesOn reports whether an idle chat will continue by itself: a subagent or a
// session it waits for wakes it. A command in the background does not count,
// since it may be a dev server that never ends. asking says whether one that
// waits for the user's answer counts.
func (s *Service) goesOn(chat string, asking bool) bool {
	if s.goesOnWithChildren(chat, asking) {
		return true
	}
	work := s.BackgroundWorkManager()
	if work == nil {
		return false
	}
	for _, item := range work.List(chat) {
		if item.Status == background.StatusRunning && (item.Kind == background.KindSubagent || item.Kind == background.KindSession) {
			return true
		}
	}
	return false
}

// AwaySessions lists the sessions that these started on other servers.
func (s *Service) AwaySessions(sessionIDs ...string) []remote.AwayChild {
	if s.remote == nil {
		return nil
	}
	return s.remote.AwaySessions(sessionIDs...)
}

// goesOnWithChildren reports whether a session that this one started will wake it
// with a report.
func (s *Service) goesOnWithChildren(chat string, asking bool) bool {
	below, err := s.sessions.HasOpenChildren(chat, asking)
	if err != nil {
		slog.Warn("read child runs failed", "session", chat, "error", err)
	}
	if below && !s.wakesSpent(chat) {
		return true
	}
	_, stopped := s.lastStopped.Load(chat)
	return !stopped && s.owesWake(chat)
}

// promptResult reads from the stored chat how a prompt ended, which a restart
// does not change. superseded is set when another prompt came after it.
func (s *Service) promptResult(chat, prompt string) (out remote.SessionState, superseded, found bool, err error) {
	splits, err := s.sessions.LoadSplit(chat, session.SplitQuery{AfterID: clientUserMessageID(prompt)})
	if errors.Is(err, session.ErrMessageGone) {
		return out, false, false, nil
	}
	if err != nil {
		return out, false, false, err
	}
	messages, _ := decodeSplits(splits)
	out.State = remote.SessionStopped
	for _, message := range messages {
		if user, ok := message.(loop.UserMessage); ok && !user.Synthetic {
			superseded = true
			break
		}
		assistant, ok := asAssistant(message)
		if !ok {
			out.State = remote.SessionStopped
			continue
		}
		text := assistantText(assistant)
		switch {
		case assistant.StopReason == loop.StopError:
			out.State, out.Error = remote.SessionFailed, text
			continue
		case assistant.StopReason == loop.StopToolUse, len(assistantToolCalls(assistant)) > 0:
			out.State = remote.SessionStopped
		default:
			out.State = remote.SessionDone
		}
		if text != "" {
			out.Reply, out.Error = text, ""
		}
	}
	if out.State == remote.SessionStopped {
		out.Error = "It was stopped before it finished: by the user, or because that server restarted."
	}
	if len(out.Reply) > awayReplyMax {
		out.Reply = strings.ToValidUTF8(out.Reply[:awayReplyMax], "") + " … [cut]"
	}
	return out, superseded, true, nil
}

const awayReplyMax = 40_000

func (r remoteSessions) questions(chat string) []remote.Question {
	var out []remote.Question
	for _, q := range r.s.PendingQuestions(chat) {
		options := make([]string, len(q.Options))
		for i, option := range q.Options {
			options[i] = r.s.redactForRemote(option)
		}
		out = append(out, remote.Question{ID: q.RequestID, Text: r.s.redactForRemote(q.Question), Options: options, Multi: q.IsMultiSelect, UserOnly: asksForAccess(q)})
	}
	return out
}

func asksForAccess(q tools.AskQuestionRequest) bool {
	return slices.Contains(q.Options, tools.FullAccessApprove)
}

// answersTo reports whether the chat is doing, or did last, what one of these
// prompts asked for.
func (s *Service) answersTo(chat string, prompts []string) bool {
	if latest, ok := s.latestPrompts.Load(chat); ok {
		return latest != "" && slices.Contains(prompts, latest.(string))
	}
	// Not since this server started.
	for _, prompt := range slices.Backward(prompts) {
		if _, superseded, found, err := s.promptResult(chat, prompt); err == nil && found {
			return !superseded
		}
	}
	return false
}

func (r remoteSessions) Working(chat string, prompts []string) bool {
	if queue, err := r.s.sessions.ListQueuedPrompts(chat); err == nil &&
		slices.ContainsFunc(queue, func(q types.QueuedPrompt) bool { return slices.Contains(prompts, q.ClientMessageID) }) {
		return true
	}
	return (r.s.IsActive(chat) || r.s.goesOn(chat, false)) && r.s.answersTo(chat, prompts)
}

func (r remoteSessions) Stop(chat string, prompts []string, all bool) error {
	for try := 0; ; try++ {
		queue, err := r.s.sessions.ListQueuedPrompts(chat)
		if err != nil {
			return err
		}
		for _, q := range queue {
			if slices.Contains(prompts, q.ClientMessageID) {
				if _, err := r.s.RemoveQueuedPrompt(chat, q.ID); err != nil {
					return err
				}
			}
		}
		if r.s.answersTo(chat, prompts) {
			r.s.Abort(chat)
			if all && session.PilotEnabled() {
				r.s.stopBelow(chat)
			}
			return nil
		}
		// A prompt that has just left the queue is seen in a moment.
		if try == 2 || !r.s.IsActive(chat) {
			return nil
		}
		time.Sleep(200 * time.Millisecond)
	}
}

// stopBelow ends every session below chat, those on other servers included. None
// of them wakes the one above it, or that would go on.
func (s *Service) stopBelow(chat string) {
	ids, err := s.sessions.Below(chat)
	if err != nil {
		slog.Warn("read sessions below failed", "session", chat, "error", err)
	}
	for _, id := range ids {
		if err := s.sessions.ReportQuietly(id); err != nil {
			slog.Warn("quiet report failed", "session", id, "error", err)
		}
	}
	for _, id := range ids {
		queue, err := s.sessions.ListQueuedPrompts(id)
		if err != nil {
			slog.Warn("read queue failed", "session", id, "error", err)
		}
		for _, qp := range queue {
			if qp.Source == "" {
				continue
			}
			if _, err := s.RemoveQueuedPrompt(id, qp.ID); err != nil {
				slog.Warn("remove queued prompt failed", "session", id, "error", err)
			}
		}
		s.Abort(id)
	}
	for _, away := range s.AwaySessions(append(ids, chat)...) {
		if away.State != "running" && away.State != "waiting" {
			continue
		}
		if _, err := s.remote.StopSession(context.Background(), away.ID); err != nil {
			slog.Warn("stop session on another server failed", "session", away.ID, "error", err)
		}
	}
}

func (r remoteSessions) Answer(chat string, a remote.SessionAnswer) error {
	header, err := r.s.sessions.Header(chat)
	if err != nil {
		return err
	}
	if header == nil {
		return errors.New("that session was deleted there")
	}
	if err := outranks(header, a.Mode); err != nil {
		return err
	}
	for _, q := range r.s.PendingQuestions(chat) {
		if q.RequestID != a.Question {
			continue
		}
		if asksForAccess(q) {
			return errors.New("only the user can give that session Full Access. Ask them to open it there")
		}
		if r.s.AnswerQuestion(chat, a.Question, tools.AskAnswer{Text: a.Text, Multi: a.Multi}) {
			return nil
		}
	}
	return errors.New("the session is not waiting for that answer any more")
}

func (r remoteSessions) Read(chat string, limit, before int64) (stdjson.RawMessage, error) {
	loaded, err := r.s.sessions.Load(chat, limit, before)
	if err != nil {
		return nil, err
	}
	if loaded == nil {
		return nil, errors.New("that session was deleted there")
	}
	raw, err := json.Marshal(loaded)
	return stdjson.RawMessage(r.s.redactForRemote(string(raw))), err
}

func (r remoteSessions) Following(n remote.News) {
	r.s.await(n)
}

// await makes a session on another server a piece of background work here, so the
// apps show that the chat waits and the user can stop waiting. It returns the
// work's id, or "".
func (s *Service) await(n remote.News) string {
	work := s.BackgroundWorkManager()
	if work == nil {
		return ""
	}
	item, err := work.Register(background.Options{SessionID: n.Chat, Kind: background.KindSession,
		Metadata: map[string]string{"session_ids": n.Session, "server": n.Server, background.Durable: "true"}})
	if err != nil {
		slog.Warn("remote: cannot show a session on another server", "session", n.Chat, "error", err)
		return ""
	}
	_ = work.SetCancel(item.ID, func() { s.remote.Unfollow(n.Ref) })
	s.away.mu.Lock()
	defer s.away.mu.Unlock()
	if s.away.work == nil {
		s.away.work = map[string]string{}
	}
	s.away.work[n.Ref] = item.ID
	return item.ID
}

// deliver ends the work that stands for a report or a question, which wakes the
// chat or joins its running turn.
func (s *Service) deliver(n remote.News, status background.Status, summary, failure string, metadata map[string]string) {
	work := s.BackgroundWorkManager()
	if work == nil {
		return
	}
	metadata["report"] = n.Ref
	s.away.mu.Lock()
	id := s.away.work[n.Ref]
	s.away.mu.Unlock()
	if _, err := work.Get(id, n.Chat); err != nil {
		id = s.await(n) // too much has happened since; it was dropped from the list
	}
	if _, err := work.Complete(id, n.Chat, status, summary, failure, metadata); err != nil {
		slog.Warn("remote: cannot hand over a report", "session", n.Chat, "error", err)
	}
}

func (r remoteSessions) Heard(n remote.News) {
	status := background.StatusFailed
	if n.State.State == remote.SessionDone {
		status = background.StatusCompleted
	}
	r.s.deliver(n, status, reportText(n), n.State.Error, map[string]string{})
}

func reportText(n remote.News) string {
	word := "failed"
	switch n.State.State {
	case remote.SessionDone:
		word = "done"
	case remote.SessionStopped:
		word = "stopped before it finished"
	case remote.SessionLost:
		word = "did not start"
	case remote.SessionGone:
		word = "not there any more"
	}
	end := ""
	if n.State.Changed != nil && *n.State.Changed > 0 {
		end = fmt.Sprintf("\n%d file(s) there differ from what this chat has seen: server(%q).changes({session: %q}) shows them, server(%q).pull({session: %q}) brings them into this chat's folder.", *n.State.Changed, n.Server, n.Session, n.Server, n.Session)
	}
	if n.State.State != remote.SessionGone {
		end += fmt.Sprintf("\nconsole.session.read({session_id: %q}) has the full transcript, console.session.prompt({session_id: %q, prompt}) follows up.", n.Session, n.Session)
	}
	head := fmt.Sprintf("Session %s on %s: %s\n", n.Session, n.Server, word)
	reply := n.State.Reply
	if reply == "" {
		return head + end
	}
	const cut = " … [cut]"
	if room := background.SummaryLimit - len(head) - len(end) - 40; len(reply) > room {
		reply = strings.ToValidUTF8(reply[:room-len(cut)], "") + cut
	}
	return head + "\nIts last reply:\n" + reply + "\n" + end
}

func (r remoteSessions) Asked(n remote.News, q remote.Question) {
	var b strings.Builder
	fmt.Fprintf(&b, "Session %s on %s waits for an answer. It asks:\n%s\n", n.Session, n.Server, q.Text)
	if len(q.Options) > 0 {
		fmt.Fprintf(&b, "Options: %s\n", strings.Join(q.Options, " | "))
	}
	if q.UserOnly {
		b.WriteString("\nOnly the user can answer this, by opening that session on " + n.Server + ". Tell them.")
	} else {
		fmt.Fprintf(&b, "\nAnswer with console.session.answer({session_id: %q, question_id: %q, answer: \"…\"}) when the answer follows from the task or from what the user said. Otherwise ask the user first; they can also answer in that session on %s. It waits about 10 minutes and then goes on without an answer.", n.Session, q.ID, n.Server)
	}
	r.s.deliver(n, background.StatusCompleted, b.String(), "", map[string]string{"question": "true"})
}

func (r remoteSessions) Dropped(n remote.News) {
	r.s.away.mu.Lock()
	id, ok := r.s.away.work[n.Ref]
	delete(r.s.away.work, n.Ref)
	r.s.away.mu.Unlock()
	if work := r.s.BackgroundWorkManager(); ok && work != nil {
		work.Dismiss(id, n.Chat)
	}
}

// carry notes the reports among the work that a chat's turn has just taken.
func (s *Service) carry(chat string, items []background.Work) {
	s.away.mu.Lock()
	defer s.away.mu.Unlock()
	for _, item := range items {
		if item.Metadata["report"] == "" {
			continue
		}
		if s.away.carried == nil {
			s.away.carried = map[string][]background.Work{}
		}
		s.away.carried[chat] = append(s.away.carried[chat], item)
	}
}

func (s *Service) takeCarried(chat string) []background.Work {
	s.away.mu.Lock()
	defer s.away.mu.Unlock()
	items := s.away.carried[chat]
	delete(s.away.carried, chat)
	return items
}

// reportsSaved is called whenever a message of the chat was stored. What its
// turn had taken before is in the history now, or in the reply to it.
func (s *Service) reportsSaved(chat string) {
	for _, item := range s.takeCarried(chat) {
		ref := item.Metadata["report"]
		if err := s.remote.Told(ref); err != nil {
			slog.Warn("remote: cannot save that a report was read", "session", chat, "error", err)
		}
		s.away.mu.Lock()
		delete(s.away.work, ref)
		delete(s.away.returned, item.ID)
		s.away.mu.Unlock()
	}
}

// returnReports gives back what the chat's turn took and never saved. The chat
// is woken for it once more, unless the user stopped the turn: then it comes with
// the next one.
func (s *Service) returnReports(chat string, stopped bool) {
	work := s.BackgroundWorkManager()
	for _, item := range s.takeCarried(chat) {
		s.away.mu.Lock()
		quiet := stopped || s.away.returned[item.ID]
		if s.away.returned == nil {
			s.away.returned = map[string]bool{}
		}
		s.away.returned[item.ID] = true
		s.away.mu.Unlock()
		if work != nil {
			work.Return(item.ID, chat, quiet)
		}
	}
}
