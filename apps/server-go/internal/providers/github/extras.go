// Reads and writes for GitHub subsystems beyond pull requests: Actions
// workflow runs and jobs, issues, and branch heads. All calls reuse the
// shared REST transport and error vocabulary in pr_http.go; no token ever
// leaves this package.
package github

import (
	"context"
	"fmt"
	"net/url"
	"path"
	"strconv"
	"strings"
)

// WorkflowRun is one GitHub Actions workflow run.
type WorkflowRun struct {
	ID         int64  `json:"id"`
	Name       string `json:"name"`
	Status     string `json:"status"`
	Conclusion string `json:"conclusion"`
	HeadSHA    string `json:"head_sha"`
	HeadBranch string `json:"head_branch"`
	HTMLURL    string `json:"html_url"`
	CreatedAt  string `json:"created_at"`
	UpdatedAt  string `json:"updated_at"`
	RunAttempt int    `json:"run_attempt"`
}

// Workflow is one GitHub Actions workflow definition.
type Workflow struct {
	ID    int64  `json:"id"`
	Name  string `json:"name"`
	Path  string `json:"path"`
	State string `json:"state"`
}

// WorkflowsPage is one page of workflow definitions.
type WorkflowsPage struct {
	Workflows  []Workflow `json:"workflows"`
	TotalCount int        `json:"total_count"`
}

// WorkflowRunsPage is one page of workflow runs; TotalCount lets callers
// decide whether another page is worth fetching.
type WorkflowRunsPage struct {
	Runs       []WorkflowRun `json:"workflow_runs"`
	TotalCount int           `json:"total_count"`
}

// ListWorkflowRuns reads one page of a repository's Actions runs. Workflow
// accepts either a workflow id or a workflow file name; status is one of
// GitHub's values (completed, in_progress, queued, ...).
func ListWorkflowRuns(ctx context.Context, token, owner, repo, branch, workflow, status string, page int) (*WorkflowRunsPage, error) {
	q := url.Values{"per_page": {"30"}, "page": {strconv.Itoa(page)}}
	if branch != "" {
		q.Set("branch", branch)
	}
	if status != "" {
		q.Set("status", status)
	}
	endpoint := fmt.Sprintf("/repos/%s/%s/actions/runs", owner, repo)
	if workflow != "" {
		endpoint = fmt.Sprintf("/repos/%s/%s/actions/workflows/%s/runs", owner, repo, url.PathEscape(path.Base(workflow)))
	}
	var out WorkflowRunsPage
	if err := restGet(ctx, token, endpoint, q, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

const workflowListPageSize = 100

// ListWorkflows reads one page of a repository's Actions workflows. Each
// workflow carries its id, name, path and state (active, disabled_*).
func ListWorkflows(ctx context.Context, token, owner, repo string, page int) (*WorkflowsPage, error) {
	q := url.Values{"per_page": {strconv.Itoa(workflowListPageSize)}, "page": {strconv.Itoa(page)}}
	var out WorkflowsPage
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/actions/workflows", owner, repo), q, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// HasActiveWorkflow reports whether a repository has at least one active
// Actions workflow. It pages until it finds one, so a repo whose first page
// is all disabled workflows still gets the right answer.
func HasActiveWorkflow(ctx context.Context, token, owner, repo string) (bool, error) {
	for page := 1; ; page++ {
		out, err := ListWorkflows(ctx, token, owner, repo, page)
		if err != nil {
			return false, err
		}
		for _, w := range out.Workflows {
			if w.State == "active" {
				return true, nil
			}
		}
		if len(out.Workflows) < workflowListPageSize {
			return false, nil
		}
	}
}

// ListWorkflowRunsForSHA reads every Actions run attached to one commit.
func ListWorkflowRunsForSHA(ctx context.Context, token, owner, repo, sha string) ([]WorkflowRun, error) {
	q := url.Values{"per_page": {"100"}, "head_sha": {sha}}
	var out WorkflowRunsPage
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/actions/runs", owner, repo), q, &out); err != nil {
		return nil, err
	}
	return out.Runs, nil
}

// CheckAnnotation is one message GitHub attached to a job, such as the
// timeout notice or an error line from a step.
type CheckAnnotation struct {
	Level   string `json:"annotation_level"`
	Message string `json:"message"`
	Path    string `json:"path"`
	Line    int    `json:"start_line"`
}

// ListJobAnnotations reads a job's annotations. A job id is also its check
// run id.
func ListJobAnnotations(ctx context.Context, token, owner, repo string, jobID int64) ([]CheckAnnotation, error) {
	var out []CheckAnnotation
	q := url.Values{"per_page": {"20"}}
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/check-runs/%d/annotations", owner, repo, jobID), q, &out); err != nil {
		return nil, err
	}
	return out, nil
}

// WorkflowStep is one step of a job, including the conclusion that tells an
// agent which command failed.
type WorkflowStep struct {
	Name       string `json:"name"`
	Status     string `json:"status"`
	Conclusion string `json:"conclusion"`
	Number     int    `json:"number"`
}

// WorkflowJob is one job of a workflow run.
type WorkflowJob struct {
	ID          int64          `json:"id"`
	RunID       int64          `json:"run_id"`
	Name        string         `json:"name"`
	Status      string         `json:"status"`
	Conclusion  string         `json:"conclusion"`
	HTMLURL     string         `json:"html_url"`
	StartedAt   string         `json:"started_at"`
	CompletedAt string         `json:"completed_at"`
	Steps       []WorkflowStep `json:"steps"`
}

// ListWorkflowJobs reads a run's jobs. filter is "latest" or "failed"; an
// empty filter means latest.
func ListWorkflowJobs(ctx context.Context, token, owner, repo string, runID int64, filter string) ([]WorkflowJob, error) {
	q := url.Values{"per_page": {"100"}}
	// GitHub only knows "latest" and "all" and silently ignores anything else,
	// so "failed" is filtered here.
	var out struct {
		Jobs []WorkflowJob `json:"jobs"`
	}
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/actions/runs/%d/jobs", owner, repo, runID), q, &out); err != nil {
		return nil, err
	}
	if filter != "failed" {
		return out.Jobs, nil
	}
	failed := out.Jobs[:0]
	for _, job := range out.Jobs {
		switch job.Conclusion {
		case "success", "skipped", "neutral", "":
		default:
			failed = append(failed, job)
		}
	}
	return failed, nil
}

// Issue is one issue row. PullRequest is set by GitHub on PRs returned from
// the issues endpoints, so callers can keep them out of issue lists.
type Issue struct {
	Number uint32 `json:"number"`
	Title  string `json:"title"`
	State  string `json:"state"`
	Body   string `json:"body"`
	User   *struct {
		Login string `json:"login"`
	} `json:"user"`
	Labels []struct {
		Name string `json:"name"`
	} `json:"labels"`
	Assignees []struct {
		Login string `json:"login"`
	} `json:"assignees"`
	HTMLURL     string    `json:"html_url"`
	Comments    int       `json:"comments"`
	CreatedAt   string    `json:"created_at"`
	UpdatedAt   string    `json:"updated_at"`
	PullRequest *struct{} `json:"pull_request"`
}

// IsPullRequest reports whether GitHub returned a PR through an issues
// endpoint; those are real issues under the hood but belong in pr.*.
func (i *Issue) IsPullRequest() bool { return i.PullRequest != nil }

// LabelNames returns just the label names, instead of the full label objects.
func (i *Issue) LabelNames() []string {
	names := make([]string, 0, len(i.Labels))
	for _, l := range i.Labels {
		names = append(names, l.Name)
	}
	return names
}

// issuesPage is one page from the issue search API, which filters PRs out at
// the source with is:issue (the REST issues list would otherwise mix them in
// and leave short pages).
type issuesPage struct {
	Items      []Issue `json:"items"`
	TotalCount int     `json:"total_count"`
}

// ListIssues reads one page of issues, newest first. labels is a list of
// label names; an issue must carry all of them.
func ListIssues(ctx context.Context, token, owner, repo, state string, labels []string, page int) (*issuesPage, error) {
	q := "repo:" + owner + "/" + repo + " is:issue"
	switch state {
	case "open", "closed":
		q += " is:" + state
	case "all", "":
	default:
		return nil, fmt.Errorf("state must be open, closed or all, not %q", state)
	}
	for _, label := range labels {
		q += " label:\"" + strings.ReplaceAll(label, "\"", "") + "\""
	}
	params := url.Values{"q": {q + " sort:updated-desc"}, "per_page": {"30"}, "page": {strconv.Itoa(page)}}
	var out issuesPage
	if err := restGet(ctx, token, "/search/issues", params, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// GetIssue reads one issue by number. A PR number resolves through the same
// endpoint, so callers check IsPullRequest and point the agent at pr.read.
func GetIssue(ctx context.Context, token, owner, repo string, number uint32) (*Issue, error) {
	var out Issue
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/issues/%d", owner, repo, number), nil, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// CreateIssueInput is one new issue.
type CreateIssueInput struct {
	Title  string
	Body   string
	Labels []string
}

// CreateIssue opens an issue and returns it.
func CreateIssue(ctx context.Context, token, owner, repo string, in CreateIssueInput) (*Issue, error) {
	body := map[string]any{"title": in.Title}
	if in.Body != "" {
		body["body"] = in.Body
	}
	if len(in.Labels) > 0 {
		body["labels"] = in.Labels
	}
	var out Issue
	if err := restWrite(ctx, token, "POST", fmt.Sprintf("/repos/%s/%s/issues", owner, repo), body, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// IssueComment is one posted issue comment.
type IssueComment struct {
	ID        int64  `json:"id"`
	Author    string `json:"author"`
	Body      string `json:"body"`
	URL       string `json:"url"`
	CreatedAt string `json:"created_at"`
}

// CreateIssueComment adds one comment to an issue.
func CreateIssueComment(ctx context.Context, token, owner, repo string, number uint32, body string) (*IssueComment, error) {
	var out struct {
		ID        int64  `json:"id"`
		Body      string `json:"body"`
		HTMLURL   string `json:"html_url"`
		CreatedAt string `json:"created_at"`
		User      *struct {
			Login string `json:"login"`
		} `json:"user"`
	}
	if err := restWrite(ctx, token, "POST", fmt.Sprintf("/repos/%s/%s/issues/%d/comments", owner, repo, number), map[string]any{"body": body}, &out); err != nil {
		return nil, err
	}
	comment := &IssueComment{ID: out.ID, Body: out.Body, URL: out.HTMLURL, CreatedAt: out.CreatedAt}
	if out.User != nil {
		comment.Author = out.User.Login
	}
	return comment, nil
}

// Branch is one repository branch: its name, head SHA and protection flag.
// Agent callers use it to check a PR head exists before creating a PR.
type Branch struct {
	Name      string `json:"name"`
	Protected bool   `json:"protected"`
	Commit    struct {
		SHA string `json:"sha"`
	} `json:"commit"`
}

// GetBranch reads one branch. GitHub's 404 is translated by the caller into
// an agent-facing "branch not found" message.
func GetBranch(ctx context.Context, token, owner, repo, branch string) (*Branch, error) {
	var out Branch
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/branches/%s", owner, repo, url.PathEscape(branch)), nil, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// DeleteBranch deletes one branch (DELETE git/refs/heads/<branch>).
// Segment-wise escaping keeps slashes in names like fix/foo intact.
func DeleteBranch(ctx context.Context, token, owner, repo, branch string) error {
	segments := strings.Split(branch, "/")
	for i, segment := range segments {
		segments[i] = url.PathEscape(segment)
	}
	ref := strings.Join(segments, "/")
	return restWrite(ctx, token, "DELETE", fmt.Sprintf("/repos/%s/%s/git/refs/heads/%s", owner, repo, ref), nil, nil)
}
