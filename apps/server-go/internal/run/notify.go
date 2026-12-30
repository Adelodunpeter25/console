// Agent lifecycle notifications: attention banners for
// questions/approvals/errors and done banners with the last assistant
// excerpt. The run service calls NotifyEvent per hub event and NotifyDone
// when a chain settles cleanly.
package run

import (
	"context"
	"fmt"
	"log/slog"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
)

const (
	notificationBodyMax     = 180
	notificationSubtitleMax = 80
)

// TruncateNotificationText collapses whitespace and truncates with ellipsis.
func TruncateNotificationText(value string, max int) string {
	single := strings.Join(strings.Fields(value), " ")
	if len([]rune(single)) <= max {
		return single
	}
	// Truncate by runes so multi-byte characters are never split.
	return strings.TrimRight(string([]rune(single)[:max-1]), " \t") + "…"
}

func cleanSubtitle(title string) string {
	trimmed := strings.Join(strings.Fields(title), " ")
	if trimmed == "" {
		return ""
	}
	return TruncateNotificationText(trimmed, notificationSubtitleMax)
}

// IsAttentionKind reports events that need a "needs attention" banner.
func IsAttentionKind(kind loop.EventKind) bool {
	switch kind {
	case loop.EventAskQuestion, loop.EventError:
		return true
	default:
		return false
	}
}

// AttentionNotification builds the needs-attention banner for an event.
func AttentionNotification(sessionID string, event loop.Event, sessionTitle string) *consolev1.NotificationEvent {
	out := &consolev1.NotificationEvent{
		Type: "notification", Kind: "needs_attention", SessionId: sessionID, Title: "Needs Your Attention",
	}
	if subtitle := cleanSubtitle(sessionTitle); subtitle != "" {
		out.Subtitle = subtitle
	}
	switch event.Kind {
	case loop.EventAskQuestion:
		body := ""
		if event.Ask != nil {
			body = event.Ask.Question
		}
		out.Body = TruncateNotificationText(body, notificationBodyMax)
	default:
		out.Title = "Agent Error"
		out.Body = TruncateNotificationText(event.Text, notificationBodyMax)
	}
	return out
}

// DoneNotification builds the clean-completion banner with an excerpt.
func DoneNotification(sessionID, sessionTitle, summary string) *consolev1.NotificationEvent {
	out := &consolev1.NotificationEvent{
		Type: "notification", Kind: "done", SessionId: sessionID, Title: "Done",
	}
	if subtitle := cleanSubtitle(sessionTitle); subtitle != "" {
		out.Subtitle = subtitle
	}
	if summary = strings.Join(strings.Fields(summary), " "); summary != "" {
		out.Body = TruncateNotificationText(summary, notificationBodyMax)
	} else {
		out.Body = "Agent finished"
	}
	return out
}

// ResumedNotification tells clients an idle session woke itself for finished
// background work. It is a silent signal (no banner): clients re-attach to the
// new run, since the old run stream has already ended.
func ResumedNotification(sessionID, message string) *consolev1.NotificationEvent {
	return &consolev1.NotificationEvent{
		Type: "notification", Kind: "resumed", SessionId: sessionID, Body: message,
	}
}

// ServerUpdatingNotification tells clients the server is about to restart on a
// new build, so the reconnect that follows is expected rather than a failure.
func ServerUpdatingNotification(commit string) *consolev1.NotificationEvent {
	return &consolev1.NotificationEvent{
		Type: "notification", Kind: "server_updating", Title: "Console server is updating",
		Body: "Restarting on " + commit + ". Reconnecting in a moment.",
	}
}

// ServerCrashedNotification tells a client that the server went down without
// being asked to and is back, so replies that were running are gone.
func ServerCrashedNotification(server string, ago time.Duration) *consolev1.NotificationEvent {
	when := ""
	switch {
	case ago >= 2*time.Hour:
		when = fmt.Sprintf(" %d hours ago", int(ago.Hours()))
	case ago >= 2*time.Minute:
		when = fmt.Sprintf(" %d minutes ago", int(ago.Minutes()))
	}
	return &consolev1.NotificationEvent{
		Type: "notification", Kind: "server_crashed", Title: "Console server restarted after a crash",
		Body: fmt.Sprintf("The server on %s crashed%s and restarted. Replies that were in progress stopped, so send those prompts again.", server, when),
	}
}

// SnoozedNotification is the wake banner: the snooze deadline passed while
// the chat sat quiet, and it finished something the user has not seen. Kind
// "done" so clients treat it exactly like a completion banner.
func SnoozedNotification(sessionID, sessionTitle string) *consolev1.NotificationEvent {
	out := &consolev1.NotificationEvent{
		Type: "notification", Kind: "done", SessionId: sessionID, Title: "Ready Again",
		Body: "Snooze ended — this chat needs you.",
	}
	if subtitle := cleanSubtitle(sessionTitle); subtitle != "" {
		out.Subtitle = subtitle
	}
	return out
}

// ReadStateNotification tells connected clients a chat's unread state changed,
// so a device reading a chat clears its dot on the others without waiting for
// the next session-list poll. Silent signal, like resume: no banner.
func ReadStateNotification(sessionID string) *consolev1.NotificationEvent {
	return &consolev1.NotificationEvent{
		Type: "notification", Kind: "read_state", SessionId: sessionID,
	}
}

// BackgroundWorkNotification tells clients a background shell status changed.
func BackgroundWorkNotification(sessionID string) *consolev1.NotificationEvent {
	return &consolev1.NotificationEvent{
		Type: "notification", Kind: "background_work", SessionId: sessionID,
	}
}

// NotifyReadState pushes the read-state signal.
func (s *Service) NotifyReadState(sessionID string) {
	if header, err := s.sessions.Header(sessionID); err == nil && header != nil && header.Temporary {
		return
	}
	if bus := s.notifier(); bus != nil {
		bus.Push(ReadStateNotification(sessionID))
	}
}

// BrowserTabsNotification tells connected clients a chat's agent browser
// tabs changed, so the Watch Browser pill refreshes once instead of polling.
// Silent signal: no banner.
func BrowserTabsNotification(sessionID string) *consolev1.NotificationEvent {
	return &consolev1.NotificationEvent{
		Type: "notification", Kind: "browser_tabs", SessionId: sessionID,
	}
}

// NotifyBrowserTabs pushes the browser-tabs signal.
func (s *Service) NotifyBrowserTabs(sessionID string) {
	if bus := s.notifier(); bus != nil {
		bus.Push(BrowserTabsNotification(sessionID))
	}
}

// SessionDeletedNotification tells connected clients a chat was deleted, so
// they can drop its state. Silent signal, like the resume signal: no banner.
func SessionDeletedNotification(sessionID string) *consolev1.NotificationEvent {
	return &consolev1.NotificationEvent{
		Type: "notification", Kind: "session_deleted", SessionId: sessionID,
	}
}

// NotifySessionSettled drops a settled chat's computer-use screenshots and
// variables, and closes the browser tabs it leaves open:
// tabs persist between runs, so settling is the end of their lifecycle.
// Refused while a run is active (the settle route guarantees that), so this
// can never race a live run opening tabs. Best-effort: a failed close stays
// owned and the tab stays open rather than leaking silently — the log names it.
func (s *Service) NotifySessionSettled(sessionID string) {
	s.cuaManager.Drop(sessionID)
	if s.browseruseManager == nil || s.browserManager == nil {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	// A viewer still in control would hold up closing the tabs.
	s.browserManager.ReleaseControl(sessionID, "")
	s.browseruseManager.CloseOwnedTabs(ctx, sessionID, s.browserManager.HandlerFor(sessionID), "session settled")
}

// NotifySessionDeleted stops the session's run, closes its browser tabs, drops its kernel
// state (runtime, owned-tab set), and pushes the deletion signal. Best-effort
// by nature: the signal reaches connected clients over the notification
// stream; tabs a client had open while offline are closed when it processes
// the event or never, depending on whether it was connected.
func (s *Service) NotifySessionDeleted(sessionID string) {
	// The run, detached shells and background/promoted subagents must not
	// outlive the session that owns them.
	s.abortAndClear(sessionID)
	s.endWaitingChild(sessionID)
	s.answerDeleted(sessionID)
	s.browseruseManager.DropSession(sessionID)
	s.simManager.Drop(sessionID)
	s.cuaManager.Drop(sessionID)
	if s.browserManager != nil {
		s.browserManager.DropSession(sessionID)
	}
	s.forgetChat(sessionID)
	go func() {
		defer crashreport.Recover()
		s.clearTemporary()
	}()
	if bus := s.notifier(); bus != nil {
		bus.Push(SessionDeletedNotification(sessionID))
	}
}

// notifyResumed pushes the silent resume signal for a wake turn.
func (s *Service) notifyResumed(sessionID, message string) {
	if header, err := s.sessions.Header(sessionID); err == nil && header != nil && header.Temporary {
		return
	}
	if bus := s.notifier(); bus != nil {
		bus.Push(ResumedNotification(sessionID, message))
	}
}

// notifyEvent pushes an attention banner for questions, approvals, and
// errors (never for aborted runs).
func (s *Service) notifyEvent(ctx context.Context, sessionID string, event loop.Event) {
	bus := s.notifier()
	if bus == nil || !IsAttentionKind(event.Kind) || ctx.Err() != nil {
		return
	}
	title := ""
	if header, err := s.sessions.Header(sessionID); err == nil && header != nil {
		if session.IsSnoozed(*header) || header.Temporary {
			return
		}
		title = header.Title
	}
	bus.Push(AttentionNotification(sessionID, event, title))
}

// notifyDone pushes the clean-completion banner with an excerpt.
func (s *Service) notifyDone(sessionID string) {
	bus := s.notifier()
	if bus == nil {
		return
	}
	title := ""
	if header, err := s.sessions.Header(sessionID); err == nil && header != nil {
		if session.IsSnoozed(*header) || header.Temporary {
			return
		}
		title = header.Title
	}
	bus.Push(DoneNotification(sessionID, title, lastAssistantExcerpt(s.sessions, sessionID)))
}

// wakeExpiredSnoozes ends snoozes whose deadline has passed: clear the
// column, move the chat back to its project section (the publish does it),
// and announce the ones that finished unseen while snoozed.
func (s *Service) wakeExpiredSnoozes() {
	if s.sessions == nil {
		return
	}
	ids, err := s.sessions.ExpiredSnoozes()
	if err != nil {
		slog.Warn("snooze sweep failed", "error", err)
		return
	}
	for _, id := range ids {
		if _, err := s.sessions.Unsnooze(id); err != nil {
			slog.Warn("snooze wake failed", "session", id, "error", err)
			continue
		}
		header, err := s.sessions.Header(id)
		if err != nil || header == nil {
			continue
		}
		if header.Unread || header.Status == "needs_attention" {
			if bus := s.notifier(); bus != nil {
				bus.Push(SnoozedNotification(id, header.Title))
			}
		}
	}
}

// lastAssistantExcerpt returns the latest assistant text turn for
// done-banner previews.
func lastAssistantExcerpt(sessions *services.SessionService, sessionID string) string {
	// Probe the newest 10 messages first to avoid a full transcript rebuild.
	loaded, err := sessions.Load(sessionID, 10, 0)
	if err != nil || loaded == nil {
		return ""
	}
	for i := len(loaded.Messages) - 1; i >= 0; i-- {
		msg, ok := decodeAssistantText(loaded.Messages[i])
		if ok && msg != "" {
			return msg
		}
	}
	// Fall back to full history only if the last 10 had no assistant text.
	if loaded.HasMore {
		if full, err := sessions.Load(sessionID, 0, 0); err == nil && full != nil {
			for i := len(full.Messages) - 1; i >= 0; i-- {
				if msg, ok := decodeAssistantText(full.Messages[i]); ok && msg != "" {
					return msg
				}
			}
		}
	}
	return ""
}
