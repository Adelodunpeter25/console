// What a session hears about the sessions it started. A child run is recorded
// when it starts and ends, and its parent reads the report as a saved message:
// at its next step while it works, or in a turn that wakes it.
package run

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"strings"
	"unicode/utf8"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// reportsLimit caps the replies of all reports read at once, in characters.
const reportsLimit = 40_000

func (dto Prompt) startedBy() string {
	switch {
	case dto.Synthetic:
		return session.StartedByWake
	case dto.Source == "":
		return session.StartedByUser
	case dto.SenderSessionID != "":
		return session.StartedBySession
	}
	return session.StartedByEvent
}

// startChildRun records the run when another session is owed its report. Turning
// the experiment off stops new reports, but not the one of a child that only
// waited for its answer.
func (s *Service) startChildRun(header *types.SessionHeader, runID string, dto Prompt) {
	if header.ParentSessionID == nil {
		return
	}
	if !session.PilotEnabled() {
		if waiting, err := s.sessions.WaitingChildRun(header.ID); err != nil || waiting == nil {
			return
		}
	}
	if err := s.sessions.StartChildRun(header.ID, *header.ParentSessionID, runID, dto.startedBy()); err != nil {
		slog.Warn("record child run failed", "session", header.ID, "error", err)
	}
}

// endChildRun records how the run ended and returns the parent to tell, or "".
// It runs before the session is free again, so a parent never sees an idle child
// without its report.
func (s *Service) endChildRun(ctx context.Context, sessionID, runID string, runErr error) string {
	// A run cut off by a shutdown is settled at the next start.
	if s.closing.Load() {
		return ""
	}
	parent, err := s.sessions.ChildRunParent(runID)
	if err != nil {
		slog.Warn("read child run failed", "session", sessionID, "error", err)
	}
	if parent == "" {
		return ""
	}
	state, summary := session.ChildFinished, ""
	switch {
	case errors.Is(context.Cause(ctx), errRunWaiting):
		state = session.ChildWaiting
	case errors.Is(context.Cause(ctx), errRunCapped):
		summary = fmt.Sprintf("PARTIAL (stopped after %d tool results):\n%s", loop.SubagentMaxTurns, lastAssistantExcerpt(s.sessions, sessionID))
	case ctx.Err() != nil:
		state = session.ChildStopped
	case runErr != nil:
		state, summary = session.ChildFailed, runErr.Error()
	default:
		summary = lastAssistantExcerpt(s.sessions, sessionID)
	}
	summary = cutReport(summary, background.SummaryLimit)
	if s.remote != nil && state != session.ChildWaiting {
		summary = strings.TrimSpace(summary + "\n" + s.remote.NotBrought(sessionID))
	}
	if err := s.sessions.EndChildRun(runID, state, summary); err != nil {
		slog.Warn("record child run failed", "session", sessionID, "error", err)
	}
	if state == session.ChildWaiting {
		return ""
	}
	if err := s.sessions.ClearQuestions(sessionID); err != nil {
		slog.Warn("clear questions failed", "session", sessionID, "error", err)
	}
	if errors.Is(context.Cause(ctx), errStarterStopped) {
		return ""
	}
	return parent
}

// launchFailed records that a session's folder could not be made, and tells the
// session that asked for it.
func (s *Service) launchFailed(sessionID string, failure string) {
	services.WorktreeLaunches.MarkFailed(sessionID, failure)
	parent, err := s.sessions.EndChildLaunch(sessionID, "It could not start: "+failure)
	if err != nil {
		slog.Warn("record failed launch failed", "session", sessionID, "error", err)
	}
	s.sessions.PublishToStarters(sessionID)
	if parent != "" {
		s.wakeIfIdle(parent)
	}
}

// ResumeChildren settles what the last shutdown or crash cut off, then wakes the
// sessions that are owed a report. It has to run before any run starts.
func (s *Service) ResumeChildren() (wake func()) {
	waiting, err := s.sessions.ChildRunsIn(session.ChildWaiting)
	if err != nil {
		slog.Warn("read child runs failed", "error", err)
	}
	cut, err := s.sessions.ChildRunsIn(session.ChildRunning)
	if err != nil {
		slog.Warn("read child runs failed", "error", err)
	}
	for _, run := range cut {
		state := session.ChildInterrupted
		if openQuestions(s.savedQuestions(run.ChildID)) > 0 {
			state = session.ChildWaiting
			s.finishRun(run.ChildID, "needs_attention")
		} else {
			s.answersRead(run.ChildID)
		}
		if err := s.sessions.EndChildRun(run.RunID, state, ""); err != nil {
			slog.Warn("record child run failed", "session", run.ChildID, "error", err)
		}
	}
	unread, err := s.sessions.ChildRunsIn(session.ChildQueued)
	if err != nil {
		slog.Warn("read messages between pilots failed", "error", err)
	}
	for _, ask := range unread {
		// Nothing starts a queue after a restart but the user's next message.
		s.unqueue(ask.ChildID, ask.RunID)
		if err := s.sessions.EndAsk(ask.RunID, session.ChildInterrupted, "Your message was not read."); err != nil {
			slog.Warn("answer message failed", "session", ask.ChildID, "error", err)
		}
	}
	return func() {
		// One of these may have been answered just before the server stopped.
		for _, run := range waiting {
			s.wakeIfIdle(run.ChildID)
		}
		s.WakeOwed()
	}
}

// reports is what a session has not read yet.
type reports struct {
	// text is what they say, intro what they are, and label the same for the user.
	text, intro, label string
	runIDs             []string
}

func (s *Service) owedReports(sessionID string) reports {
	owed, err := s.sessions.OwedReports(sessionID)
	if err != nil {
		slog.Warn("read owed reports failed", "session", sessionID, "error", err)
	}
	if len(owed) == 0 {
		return reports{}
	}
	var out reports
	// Only the last run of each child is spelled out, but every answer to a message.
	last := map[string]int{}
	key := func(report session.ChildReport) string {
		if session.IsAsk(report.RunID) {
			return report.RunID
		}
		return report.ChildID
	}
	readable := false
	answers := 0
	for i, report := range owed {
		out.runIDs = append(out.runIDs, report.RunID)
		last[key(report)] = i
		readable = readable || !report.Temporary
		if report.Pilot {
			answers++
		}
	}
	out.intro, out.label = "Sessions you started have ended.", "Session finished"
	switch {
	case answers == len(owed):
		out.intro, out.label = "Another pilot answered your message.", "Pilot answered"
	case answers > 0:
		out.intro = "Sessions you started have ended, and another pilot answered your message."
	}
	if len(last) > 1 && answers < len(owed) {
		out.label = fmt.Sprintf("%d sessions finished", len(last))
	}
	var b strings.Builder
	for i, report := range owed {
		if last[key(report)] != i {
			continue
		}
		kind := "Session"
		switch {
		case report.Temporary:
			kind = "Temporary session"
		case report.Pilot:
			kind = "Pilot"
		}
		where := report.ChildID
		if report.Project != "" {
			where += fmt.Sprintf(", in project %q", report.Project)
		}
		fmt.Fprintf(&b, "%s %q (%s): %s\n", kind, report.Title, where, reportState(report.State))
		if report.Summary != "" {
			b.WriteString(cutReport(report.Summary, reportsLimit/len(last)) + "\n")
		}
		below, err := s.sessions.OpenChildTitles(report.ChildID)
		if err != nil {
			slog.Warn("read child runs failed", "session", report.ChildID, "error", err)
		}
		if len(below) > 0 {
			b.WriteString("Sessions it started that have not ended: " + strings.Join(below, ", ") + "\n")
		}
		b.WriteString("\n")
	}
	if readable {
		b.WriteString("console.session.read({session_id}) has the full transcript of each that is not temporary.")
	}
	out.text = strings.TrimSpace(b.String())
	return out
}

func reportState(state string) string {
	switch state {
	case session.ChildFinished:
		return "finished. Its last reply:"
	case session.ChildFailed:
		return "failed:"
	case session.ChildStopped:
		return "was stopped before it finished."
	case session.ChildInterrupted:
		return "was cut off when the server restarted, before it finished."
	}
	return state
}

func cutReport(text string, limit int) string {
	// A message that is not valid UTF-8 cannot be saved.
	text = strings.ToValidUTF8(text, "\uFFFD")
	if utf8.RuneCountInString(text) <= limit {
		return text
	}
	return string([]rune(text)[:limit]) + " … [cut]"
}

// readReports saves the reports a session is owed as a message in its history.
// They count as read only once that is done, so a crash can repeat one but not
// lose it.
func (s *Service) readReports(sessionID, mode string) (*loop.UserMessage, string) {
	owed := s.owedReports(sessionID)
	if len(owed.runIDs) == 0 {
		return nil, ""
	}
	message := loop.UserMessage{
		Role: loop.RoleUser, Synthetic: true, ApprovalMode: mode, WakeLabel: owed.label,
		Content: owed.intro + " This is an automatic report, not a message from the user.\n\n" + owed.text,
	}
	record := userMessageRecord(message)
	if err := s.sessions.AppendMessage(sessionID, record); err != nil {
		slog.Warn("save reports failed", "session", sessionID, "error", err)
		return nil, ""
	}
	s.reportsRead(sessionID, owed.runIDs)
	return &message, record.ID
}

func (s *Service) reportsRead(sessionID string, runIDs []string) {
	if err := s.sessions.ReportsDelivered(runIDs); err != nil {
		slog.Warn("mark reports read failed", "session", sessionID, "error", err)
		return
	}
	if len(runIDs) > 0 {
		go func() {
			defer crashreport.Recover()
			s.clearTemporary()
		}()
	}
}

// joinReports puts the reports that came in since the last step into the running
// turn.
func (s *Service) joinReports(ctx context.Context, sessionID, mode string, turns *turnTracker, push func(loop.Event)) []loop.UserMessage {
	if ctx.Err() != nil {
		return nil
	}
	message, id := s.readReports(sessionID, mode)
	if message == nil {
		return nil
	}
	turns.wake(id)
	s.snapshots.drop(sessionID)
	push(loop.Event{Kind: loop.EventBackgroundContinue, Text: message.WakeLabel, Message: []background.Work{}})
	push(loop.Event{Kind: loop.EventTurnStart})
	return []loop.UserMessage{*message}
}

func (s *Service) owesWake(sessionID string) bool {
	owes, err := s.sessions.OwesWake(sessionID)
	if err != nil {
		slog.Warn("read owed reports failed", "session", sessionID, "error", err)
	}
	return owes
}

// resetWakes starts the count of automatic wakes again when the one a session
// answers to writes: the user, or the session that started it.
func (s *Service) resetWakes(header *types.SessionHeader, dto Prompt) {
	fromParent := header.ParentSessionID != nil && dto.SenderSessionID == *header.ParentSessionID
	if s.remote != nil && dto.SenderSessionID != "" {
		from, _ := s.remote.StartedFrom(header.ID)
		fromParent = fromParent || from == dto.SenderSessionID
	}
	if dto.Synthetic || dto.Source != "" && !fromParent {
		return
	}
	if err := s.sessions.ResetWakes(header.ID); err != nil {
		slog.Warn("reset wake count failed", "session", header.ID, "error", err)
	}
}

// endWedgedChild reports a child whose run never came back after it was ended.
func (s *Service) endWedgedChild(sessionID string, ar *activeRun) {
	if ar == nil || s.closing.Load() {
		return
	}
	parent, err := s.sessions.ChildRunParent(ar.runID)
	if err != nil || parent == "" {
		return
	}
	if openQuestions(s.savedQuestions(sessionID)) > 0 {
		err = s.sessions.EndChildRun(ar.runID, session.ChildWaiting, "")
	} else {
		err = s.sessions.EndChildRun(ar.runID, session.ChildStopped, "")
	}
	if err != nil {
		slog.Warn("record child run failed", "session", sessionID, "error", err)
	}
	s.wakeIfIdle(sessionID)
	s.wakeIfIdle(parent)
}

// endWaitingChild reports a child that was deleted while it waited for the user.
func (s *Service) endWaitingChild(sessionID string) {
	run, err := s.sessions.WaitingChildRun(sessionID)
	if err != nil || run == nil {
		return
	}
	if err := s.sessions.EndChildRun(run.RunID, session.ChildStopped, "It was deleted while it waited for the user's answer."); err != nil {
		slog.Warn("record child run failed", "session", sessionID, "error", err)
		return
	}
	s.answersRead(sessionID)
	s.wakeIfIdle(run.ParentID)
}
