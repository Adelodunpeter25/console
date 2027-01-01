package console

import (
	"context"
	"errors"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
)

// childReportLimit cuts a report in the list: the full one has already reached
// the session, and session.read has the transcript.
const childReportLimit = 1000

func (r *Runtime) sessionsChildren(context.Context, map[string]any) (*jskernel.Result, error) {
	if err := r.requireSessions(); err != nil {
		return nil, err
	}
	if !session.PilotEnabled() {
		return nil, errors.New("console.session.children is turned off")
	}
	children, err := r.sessions.Children(r.sessionID)
	if err != nil {
		return nil, err
	}
	out := make([]map[string]any, 0, len(children))
	starters := []string{r.sessionID}
	for _, child := range children {
		starters = append(starters, child.ID)
		entry := map[string]any{
			"session_id": child.ID, "title": child.Title, "parent_session_id": child.ParentSessionID,
			"state": child.RunState(r.active != nil && r.active(child.ID)), "approval_mode": child.ApprovalMode,
			"tokens": map[string]any{"input": child.Input, "output": child.Output},
		}
		if child.LastReport != "" {
			entry["last_report"] = cutChildReport(child.LastReport)
		}
		if child.OtherProject && child.ProjectID != nil {
			entry["project_id"] = *child.ProjectID
		}
		if child.Worktree != nil {
			entry["branch"] = child.Worktree.Branch
		}
		out = append(out, entry)
	}
	if r.servers != nil {
		for _, child := range r.servers.AwaySessions(starters...) {
			entry := map[string]any{
				"session_id": child.ID, "title": child.Title, "parent_session_id": child.Chat,
				"server": child.Server, "state": child.State,
			}
			if child.LastReport != "" {
				entry["last_report"] = cutChildReport(child.LastReport)
			}
			if child.Branch != "" {
				entry["branch"] = child.Branch
			}
			out = append(out, entry)
		}
	}
	return marshalResult(out)
}

func cutChildReport(text string) string {
	report := []rune(text)
	if len(report) <= childReportLimit {
		return text
	}
	return string(report[:childReportLimit]) + " … [cut]"
}
