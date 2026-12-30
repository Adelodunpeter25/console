// CI watches: an agent asks to be woken when every GitHub Actions run of a
// commit has finished. Webhook events and a periodic poll both feed the same
// evaluation, and whichever finishes the watch first wakes the session once.
package pullrequest

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

var (
	ciNoRunsTimeout    = 3 * time.Minute
	ciWatchTimeout     = 6 * time.Hour
	ciWorkflowRechecks = 3
	ciWorkflowRetry    = time.Second
)

// CIWatch is one commit a session is waiting on.
type CIWatch struct {
	ID        string `json:"id"`
	SessionID string `json:"session_id"`
	Owner     string `json:"repo_owner"`
	Repo      string `json:"repo_name"`
	SHA       string `json:"sha"`
	Branch    string `json:"branch,omitempty"`
	CreatedAt int64  `json:"created_at"`
}

var ciWatchColumns = `id, session_id, repo_owner, repo_name, sha, branch, created_at`

func (s *Service) queryCIWatches(where string, args ...any) ([]CIWatch, error) {
	if s.database == nil {
		return nil, nil
	}
	rows, err := s.database.Global().Query(`SELECT `+ciWatchColumns+` FROM github_ci_watches `+where, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []CIWatch
	for rows.Next() {
		var w CIWatch
		if err := rows.Scan(&w.ID, &w.SessionID, &w.Owner, &w.Repo, &w.SHA, &w.Branch, &w.CreatedAt); err != nil {
			return nil, err
		}
		out = append(out, w)
	}
	return out, rows.Err()
}

// CreateCIWatch starts watching a commit (or a branch's current head). When
// every run has already finished, or the repository has no active Actions
// workflow at all, it answers at once and stores nothing; the no-CI answer is
// informational (status "finished", summary says there is no CI to wait for).
// A repository whose workflows exist but did not trigger for this commit is
// still watched, and evaluateCI gives up after ciNoRunsTimeout.
func (s *Service) CreateCIWatch(ctx context.Context, sessionID, owner, repo, branch, sha string) (map[string]any, error) {
	if s.database == nil || sessionID == "" {
		return nil, errors.New("CI watches need a session")
	}
	token, err := prToken()
	if err != nil {
		return nil, err
	}
	owner, repo = strings.ToLower(owner), strings.ToLower(repo)
	sha = strings.TrimSpace(sha)
	if sha == "" {
		if strings.TrimSpace(branch) == "" {
			return nil, errors.New("pass branch or sha to say which commit to watch")
		}
		found, err := github.GetBranch(ctx, token, owner, repo, branch)
		if err != nil {
			if errors.Is(err, github.ErrNotFound) {
				return nil, fmt.Errorf("branch %q was not found on GitHub; push it first", branch)
			}
			return nil, err
		}
		sha = found.Commit.SHA
	} else {
		// Runs and webhooks are matched on the full SHA only.
		if sha, err = github.GetCommitSHA(ctx, token, owner, repo, sha); err != nil {
			return nil, err
		}
	}
	w := CIWatch{ID: "ciw_" + utils.RandomID(), SessionID: sessionID, Owner: owner, Repo: repo, SHA: sha, Branch: branch, CreatedAt: time.Now().UnixMilli()}
	out := map[string]any{"id": w.ID, "sha": sha, "repo_owner": owner, "repo_name": repo}

	// A repo with no active workflow can never produce a run for this commit,
	// so waiting would only stall until the grace period expires. Answer now
	// instead. A lookup failure falls through to the watch below, which still
	// ends with the no-runs message after ciNoRunsTimeout.
	if !s.hasActiveWorkflow(ctx, token, owner, repo) {
		out["status"], out["summary"] = "finished", fmt.Sprintf("No GitHub Actions workflows found in %s/%s, so there is no CI to wait for.", owner, repo)
		return out, nil
	}

	if _, err := s.database.Global().Exec(`INSERT INTO github_ci_watches (`+ciWatchColumns+`) VALUES (?, ?, ?, ?, ?, ?, ?)`,
		w.ID, w.SessionID, w.Owner, w.Repo, w.SHA, w.Branch, w.CreatedAt); err != nil {
		return nil, err
	}
	s.EnsureRepoHook(ctx, owner, repo)

	done, summary, err := s.evaluateCI(ctx, token, w, false)
	if err != nil {
		s.finishCIWatch(w.ID)
		return nil, err
	}
	if done && s.finishCIWatch(w.ID) {
		out["status"], out["summary"] = "finished", summary
		return out, nil
	}
	out["status"] = "watching"
	out["note"] = "Watching. Stop here and end your turn — do not poll ci.runs/ci.jobs, sleep, or loop to check progress. The session wakes once with the result when every run of this commit has finished."
	return out, nil
}

// hasActiveWorkflow reports whether the repository has any active Actions
// workflow, re-checking briefly before concluding it has none: a workflow
// added in the very push being watched may not be listed yet. Any lookup
// error counts as "unknown" (true), so the caller falls back to watching and
// the grace period in evaluateCI still ends the wait.
func (s *Service) hasActiveWorkflow(ctx context.Context, token, owner, repo string) bool {
	for i := 0; i < ciWorkflowRechecks; i++ {
		if i > 0 {
			select {
			case <-ctx.Done():
				return true
			case <-time.After(ciWorkflowRetry):
			}
		}
		has, err := github.HasActiveWorkflow(ctx, token, owner, repo)
		if err != nil {
			return true
		}
		if has {
			return true
		}
	}
	return false
}

// ListCIWatches returns a session's pending watches.
func (s *Service) ListCIWatches(sessionID string) ([]CIWatch, error) {
	return s.queryCIWatches(`WHERE session_id = ? ORDER BY created_at`, sessionID)
}

// DeleteCIWatch cancels one of a session's watches.
func (s *Service) DeleteCIWatch(sessionID, id string) (bool, error) {
	if s.database == nil {
		return false, nil
	}
	res, err := s.database.Global().Exec(`DELETE FROM github_ci_watches WHERE id = ? AND session_id = ?`, id, sessionID)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	return n > 0, nil
}

// finishCIWatch removes the row and reports whether this caller won, so a
// webhook and the poller racing never wake a session twice.
func (s *Service) finishCIWatch(id string) bool {
	res, err := s.database.Global().Exec(`DELETE FROM github_ci_watches WHERE id = ?`, id)
	if err != nil {
		return false
	}
	n, _ := res.RowsAffected()
	return n > 0
}

// evaluateCI reports whether a watch has a final answer. A commit with no
// runs yet stays pending until ciNoRunsTimeout: the repo has workflows, but
// none triggered for this commit (path filters, dispatch-only, ...), and
// GitHub can also be slow to register a run. Repos with no workflow at all
// never reach here; CreateCIWatch answers them immediately.
func (s *Service) evaluateCI(ctx context.Context, token string, w CIWatch, enforceTimeouts bool) (bool, string, error) {
	runs, err := github.ListWorkflowRunsForSHA(ctx, token, w.Owner, w.Repo, w.SHA)
	if err != nil {
		return false, "", err
	}
	short := w.SHA
	if len(short) > 7 {
		short = short[:7]
	}
	where := w.Owner + "/" + w.Repo
	age := time.Since(time.UnixMilli(w.CreatedAt))
	if len(runs) == 0 {
		if enforceTimeouts && age > ciNoRunsTimeout {
			return true, fmt.Sprintf("No CI runs appeared for %s in %s after %d minutes. The repository has workflows, but none triggered for this commit.", short, where, int(ciNoRunsTimeout.Minutes())), nil
		}
		return false, "", nil
	}
	var bad []github.WorkflowRun
	for _, run := range runs {
		if run.Status != "completed" {
			if enforceTimeouts && age > ciWatchTimeout {
				return true, fmt.Sprintf("CI for %s in %s was still running after %d hours; check it with github.ci.runs.", short, where, int(ciWatchTimeout.Hours())), nil
			}
			return false, "", nil
		}
		switch run.Conclusion {
		case "success", "skipped", "neutral":
		default:
			bad = append(bad, run)
		}
	}
	if len(bad) == 0 {
		return true, fmt.Sprintf("CI passed for %s in %s (%d runs).", short, where, len(runs)), nil
	}

	allCancelled := true
	for _, run := range bad {
		if run.Conclusion != "cancelled" {
			allCancelled = false
		}
	}
	var b strings.Builder
	switch {
	case allCancelled:
		fmt.Fprintf(&b, "CI was cancelled for %s in %s. A cancel can be a job timeout, a manual cancel, or a newer push replacing the run, so it is not necessarily a code problem.", short, where)
	default:
		fmt.Fprintf(&b, "CI failed for %s in %s.", short, where)
	}
	for i, run := range bad {
		if i == maxDescribedRuns {
			fmt.Fprintf(&b, "\n- and %d more runs did not pass; see github.ci.runs.", len(bad)-i)
			break
		}
		fmt.Fprintf(&b, "\n- %s %s: %s (run %d, %s)", run.Name, conclusionLabel(run.Conclusion), s.failureReason(ctx, token, w, run), run.ID, run.HTMLURL)
	}
	if !allCancelled {
		b.WriteString("\nUse github.ci.jobs({run_id}) for the full job and step list.")
	}
	return true, b.String(), nil
}

var maxDescribedRuns = 3

func conclusionLabel(conclusion string) string {
	switch conclusion {
	case "cancelled":
		return "was cancelled"
	case "timed_out":
		return "timed out"
	case "failure":
		return "failed"
	case "startup_failure":
		return "failed to start"
	case "action_required":
		return "needs approval"
	default:
		return conclusion
	}
}

// failureReason names the failing job and step and quotes GitHub's own
// message (a timeout notice, an error annotation) when there is one. A lookup
// failure degrades to a generic note rather than blocking the wake.
func (s *Service) failureReason(ctx context.Context, token string, w CIWatch, run github.WorkflowRun) string {
	jobs, err := github.ListWorkflowJobs(ctx, token, w.Owner, w.Repo, run.ID, "latest")
	if err != nil {
		return "reason unavailable"
	}
	var parts []string
	for _, job := range jobs {
		switch job.Conclusion {
		case "success", "skipped", "neutral", "":
			continue
		}
		if len(parts) == maxDescribedJobs {
			parts = append(parts, "more jobs also did not pass")
			break
		}
		part := fmt.Sprintf("job %q %s", job.Name, conclusionLabel(job.Conclusion))
		for _, step := range job.Steps {
			if step.Conclusion != "" && step.Conclusion != "success" && step.Conclusion != "skipped" {
				part += fmt.Sprintf(" at step %q", step.Name)
				break
			}
		}
		if msg := firstAnnotation(ctx, token, w, job.ID); msg != "" {
			part += ": " + msg
		}
		parts = append(parts, part)
	}
	if len(parts) == 0 {
		return "no job details reported"
	}
	return strings.Join(parts, "; ")
}

var maxDescribedJobs = 3

func firstAnnotation(ctx context.Context, token string, w CIWatch, jobID int64) string {
	notes, err := github.ListJobAnnotations(ctx, token, w.Owner, w.Repo, jobID)
	if err != nil {
		return ""
	}
	for _, n := range notes {
		if n.Level != "failure" || strings.TrimSpace(n.Message) == "" {
			continue
		}
		msg := strings.Join(strings.Fields(n.Message), " ")
		if len(msg) > 240 {
			msg = msg[:240] + "…"
		}
		if n.Path != "" && n.Path != ".github" {
			msg = fmt.Sprintf("%s (%s:%d)", msg, n.Path, n.Line)
		}
		return msg
	}
	return ""
}

func ciWake(w CIWatch, summary string) Wake {
	prompt := "[GitHub CI] " + summary + " This watch is finished and removed. Report the result; do not poll ci.runs for this commit or start another watch for it."
	return Wake{SessionID: w.SessionID, Prompt: prompt}
}

// ciWakesForCommit evaluates the watches on one commit after a workflow_run
// event and returns the sessions whose watch just finished.
func (s *Service) ciWakesForCommit(owner, repo, sha string) []Wake {
	watches, err := s.queryCIWatches(`WHERE repo_owner = ? AND repo_name = ? AND sha = ?`, owner, repo, sha)
	if err != nil || len(watches) == 0 {
		return nil
	}
	token, err := prToken()
	if err != nil {
		return nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	var wakes []Wake
	for _, w := range watches {
		done, summary, err := s.evaluateCI(ctx, token, w, true)
		if err != nil || !done || !s.finishCIWatch(w.ID) {
			continue
		}
		wakes = append(wakes, ciWake(w, summary))
	}
	return wakes
}

// pollCIWatches is the fallback for repos whose webhook is not active: it
// checks every pending watch and wakes the sessions whose commit finished.
func (s *Service) pollCIWatches() {
	watches, err := s.queryCIWatches(`ORDER BY created_at`)
	if err != nil || len(watches) == 0 || s.Wake == nil {
		return
	}
	token, err := prToken()
	if err != nil {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	for _, w := range watches {
		done, summary, err := s.evaluateCI(ctx, token, w, true)
		if err != nil {
			slog.Debug("poll ci watch", "watch", w.ID, "error", err)
			continue
		}
		if done && s.finishCIWatch(w.ID) {
			s.Wake(ciWake(w, summary))
		}
	}
}
