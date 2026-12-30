package run

import (
	"errors"
	"fmt"
	"log/slog"
	"slices"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/secrets"
)

// backgroundContext claims completed detached work immediately before a
// provider request. It is deliberately not persisted as a chat message and is
// never injected into a provider stream that is already in flight.
const backgroundContextOutputLimit = 12_000

func (s *Service) backgroundContext(sessionID string) string {
	work := s.BackgroundWorkManager()
	if work == nil {
		return ""
	}
	completed := work.TakeCompletions(sessionID)
	if len(completed) == 0 {
		return ""
	}
	s.carry(sessionID, completed)
	return s.renderBackgroundWork(sessionID, completed)
}

func (s *Service) renderBackgroundWork(sessionID string, completed []background.Work) string {
	lines := make([]string, 0, len(completed)*6)
	for _, item := range completed {
		status := string(item.Status)
		if item.Status == background.StatusCancelled {
			status = "cancelled by user"
			lines = append(lines, "Note: This background work was killed by the user and will not complete.")
		}
		if item.Kind == background.KindSubagent {
			name := item.Metadata["name"]
			if name == "" {
				name = "subagent"
			}
			if role := item.Metadata["role"]; role != "" {
				name += " (" + role + ")"
			}
			lines = append(lines, fmt.Sprintf("Subagent %s: %s", name, status))
		} else {
			lines = append(lines, fmt.Sprintf("Background work %s (%s): %s", item.ID, item.Kind, status))
		}
		lines = append(lines, "Status: "+string(item.Status))
		if command := item.Metadata["command"]; command != "" {
			lines = append(lines, "Command: "+command)
		}
		if server := item.Metadata["server"]; server != "" {
			lines = append(lines, "Server: "+server)
		}
		if device := item.Metadata["device"]; device != "" {
			lines = append(lines, "Device: "+device)
		}
		if exitCode := item.Metadata["exit_code"]; exitCode != "" {
			lines = append(lines, "Exit code: "+exitCode)
		}
		if item.Kind == background.KindSubagent {
			lines = append(lines, "Background work: "+item.ID)
			if id := item.Metadata["subagent_id"]; id != "" {
				lines = append(lines, "Subagent ID: "+id)
			}
			if item.ParentCallID != "" {
				lines = append(lines, "Parent tool call: "+item.ParentCallID)
			}
			if task := item.Metadata["prompt"]; task != "" {
				lines = append(lines, "Task: "+task)
			}
			if item.Metadata["partial"] == "true" {
				lines = append(lines, "Result: partial (turn cap reached)")
			}
		}
		if item.Summary != "" {
			lines = append(lines, "Summary: "+item.Summary)
		}
		if item.Metadata["summary_truncated"] == "true" {
			if item.Kind == background.KindSubagent {
				lines = append(lines, "Summary truncated; open the subagent details panel for the full report.")
			} else {
				lines = append(lines, "Summary truncated; use the work's backend to read the full output.")
			}
		}
		if item.Error != "" {
			lines = append(lines, "Error: "+item.Error)
		}
		if ids := item.Metadata["session_ids"]; ids != "" {
			lines = append(lines, "Sessions: "+ids)
		}
		if jobID := item.Metadata["job_id"]; jobID != "" {
			if jobs := s.bashJobManager(); jobs != nil {
				if output, err := jobs.Output(jobID, sessionID, 0, backgroundContextOutputLimit); err == nil {
					if output.Stdout != "" {
						lines = append(lines, "stdout:\n"+output.Stdout)
					}
					if output.Stderr != "" {
						lines = append(lines, "stderr:\n"+output.Stderr)
					}
					if output.Truncated {
						lines = append(lines, "Output was truncated; use bashJob for the complete output.")
					}
				}
			}
			lines = append(lines, "Use bashJob with jobId=\""+jobID+"\" for complete shell output.")
		}
	}
	return secrets.Redact(strings.Join(lines, "\n"))
}

// wakeIfIdle continues an idle session when finished background work is
// waiting to be delivered. While a run is active nothing is needed: the next
// provider request claims the completion. A lost race (a user turn started
// first) is fine for the same reason.
func (s *Service) wakeIfIdle(sessionID string) {
	work := s.BackgroundWorkManager()
	if work == nil || s.sessions == nil || s.IsActive(sessionID) || !work.HasUndelivered(sessionID) {
		return
	}
	if s.remote != nil && s.remote.Closing() {
		return // the next start delivers a report that is on disk
	}
	if _, err := s.StartRun(sessionID, Prompt{Synthetic: true}); err != nil && !errors.Is(err, ErrActive) {
		slog.Warn("background wake failed", "session", sessionID, "error", err)
	}
}

// wakeContext claims the finished work and renders the synthetic user turn.
// It returns false when nothing is left to deliver.
func (s *Service) wakeContext(sessionID string) (string, []background.Work, bool) {
	work := s.BackgroundWorkManager()
	if work == nil {
		return "", nil, false
	}
	items := work.TakeCompletions(sessionID)
	if len(items) == 0 {
		return "", nil, false
	}
	s.carry(sessionID, items)
	if allCancelled(items) {
		return "Background work was cancelled by the user while you were idle. Do not wait for it to complete.\n\n" + s.renderBackgroundWork(sessionID, items), items, true
	}
	return "Background work finished while you were idle. Review the results and continue the task.\n\n" + s.renderBackgroundWork(sessionID, items), items, true
}

// subagentEndEvent closes a subagent row on the wake turn. A subagent that
// outlived its parent run may have lost its lifecycle frame when that run's
// hub closed; the wake is the first new stream both clients can see.
func subagentEndEvent(work background.Work) *loop.Event {
	if work.Kind != background.KindSubagent || work.Status == background.StatusRunning {
		return nil
	}
	id := work.Metadata["subagent_id"]
	if id == "" {
		return nil
	}
	status := ""
	switch work.Status {
	case background.StatusCompleted:
		status = "completed"
	case background.StatusFailed, background.StatusTimedOut:
		status = "error"
	case background.StatusCancelled:
		status = "aborted"
	default:
		return nil
	}
	return &loop.Event{Kind: loop.EventSubagentEnd, Subagent: loop.SubagentEndInfo{
		SubagentID: id, Status: status, Summary: work.Summary, Error: work.Error,
	}}
}

func allCancelled(items []background.Work) bool {
	for _, item := range items {
		if item.Status != background.StatusCancelled {
			return false
		}
	}
	return len(items) > 0
}

// wakeMessage is the short human label carried on the wake event so clients
// can say what resumed the agent.
func wakeMessage(items []background.Work) string {
	kinds := map[background.Kind]bool{}
	for _, item := range items {
		kinds[item.Kind] = true
	}
	cancelled := allCancelled(items)
	switch {
	case len(kinds) > 1:
		if cancelled {
			return "Background work cancelled, continuing agent"
		}
		return "Background work completed, continuing agent"
	case kinds[background.KindSubagent]:
		if cancelled {
			return "Subagent cancelled, continuing agent"
		}
		return "Subagent completed, continuing agent"
	case kinds[background.KindBrowser]:
		return "Browser handed back, continuing agent"
	case kinds[background.KindSim]:
		if cancelled {
			return "Device boot cancelled, continuing agent"
		}
		return "Device booted, continuing agent"
	case kinds[background.KindSession]:
		if cancelled {
			return "Session wait cancelled, continuing agent"
		}
		if !slices.ContainsFunc(items, func(item background.Work) bool { return item.Metadata["question"] == "" }) {
			return "Session asked a question, continuing agent"
		}
		return "Session finished, continuing agent"
	default:
		if cancelled {
			return "Bash tool cancelled, continuing agent"
		}
		return "Bash tool completed, continuing agent"
	}
}
