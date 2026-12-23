package github

import (
	"context"
	"errors"
	"fmt"
	"strconv"
	"strings"

	prv "github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

// githubToken loads the stored PAT for one direct GitHub call. The PR
// service loads its own token; these handlers talk to the provider directly.
func githubToken() (string, error) {
	cred, err := prv.LoadCredential()
	if err != nil || strings.TrimSpace(cred.Token) == "" {
		return "", fmt.Errorf("GitHub is not connected; connect it in Settings first")
	}
	return strings.TrimSpace(cred.Token), nil
}

// pageArg reads a numeric pagination cursor; empty means page one.
func pageArg(args map[string]any, name string) (int, error) {
	s, _ := args[name].(string)
	if s == "" {
		return 1, nil
	}
	n, err := strconv.Atoi(s)
	if err != nil || n < 1 {
		return 0, fmt.Errorf("%s must be a positive page number, got %q", name, s)
	}
	return n, nil
}

// int64Arg reads a required positive integer argument.
func int64Arg(args map[string]any, name string) (int64, error) {
	var value float64
	switch n := args[name].(type) {
	case float64:
		value = n
	case int:
		value = float64(n)
	case int32:
		value = float64(n)
	case int64:
		value = float64(n)
	default:
		return 0, fmt.Errorf("%s must be a whole number", name)
	}
	if value <= 0 || value != float64(int64(value)) {
		return 0, fmt.Errorf("%s must be a positive whole number", name)
	}
	return int64(value), nil
}

// stringListArg reads an optional array of strings.
func stringListArg(args map[string]any, name string) ([]string, error) {
	raw, present := args[name]
	if !present {
		return nil, nil
	}
	list, ok := raw.([]any)
	if !ok {
		return nil, fmt.Errorf("%s must be an array of strings", name)
	}
	out := make([]string, 0, len(list))
	for _, item := range list {
		s, ok := item.(string)
		if !ok {
			return nil, fmt.Errorf("%s must be an array of strings", name)
		}
		if s != "" {
			out = append(out, s)
		}
	}
	return out, nil
}

// repoTarget is the resolved owner/repo echoed back on every result, so an
// agent can state with certainty which repository it acted on.
func (r *Runtime) repoTarget(args map[string]any) (string, string, map[string]any, error) {
	owner, repo, err := r.prRepo(args)
	if err != nil {
		return "", "", nil, err
	}
	return owner, repo, map[string]any{"repo_owner": owner, "repo_name": repo}, nil
}

func (r *Runtime) CiRuns(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	page, err := pageArg(args, "cursor")
	if err != nil {
		return nil, err
	}
	branch, _ := args["branch"].(string)
	workflow, _ := args["workflow"].(string)
	status, _ := args["status"].(string)
	resp, err := prv.ListWorkflowRuns(ctx, token, owner, repo, branch, workflow, status, page)
	if err != nil {
		return nil, err
	}
	runs := make([]map[string]any, 0, len(resp.Runs))
	for _, run := range resp.Runs {
		runs = append(runs, map[string]any{
			"id": run.ID, "name": run.Name, "status": run.Status,
			"conclusion": run.Conclusion, "head_sha": run.HeadSHA,
			"head_branch": run.HeadBranch, "url": run.HTMLURL,
			"created_at": run.CreatedAt, "updated_at": run.UpdatedAt,
			"run_attempt": run.RunAttempt,
		})
	}
	out["runs"] = runs
	out["total_count"] = resp.TotalCount
	out["cursor"] = ""
	if len(resp.Runs) == 30 {
		out["cursor"] = strconv.Itoa(page + 1)
	}
	out["has_more"] = out["cursor"] != ""
	return marshalResult(out)
}

func (r *Runtime) CiWatch(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, err := r.prRepo(args)
	if err != nil {
		return nil, err
	}
	branch, _ := args["branch"].(string)
	sha, _ := args["sha"].(string)
	out, err := pulls.CreateCIWatch(ctx, r.sessionID, owner, repo, branch, sha)
	if err != nil {
		return nil, err
	}
	return marshalResult(out)
}

func (r *Runtime) CiWatches(_ context.Context, _ map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	watches, err := pulls.ListCIWatches(r.sessionID)
	if err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"watches": watches})
}

func (r *Runtime) CiUnwatch(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	id, err := requiredArgString(args, "id")
	if err != nil {
		return nil, err
	}
	removed, err := pulls.DeleteCIWatch(r.sessionID, id)
	if err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"id": id, "cancelled": removed})
}

func (r *Runtime) CiJobs(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	runID, err := int64Arg(args, "run_id")
	if err != nil {
		return nil, err
	}
	filter, _ := args["filter"].(string)
	jobs, err := prv.ListWorkflowJobs(ctx, token, owner, repo, runID, filter)
	if err != nil {
		return nil, err
	}
	items := make([]map[string]any, 0, len(jobs))
	for _, job := range jobs {
		steps := make([]map[string]any, 0, len(job.Steps))
		for _, step := range job.Steps {
			steps = append(steps, map[string]any{
				"name": step.Name, "status": step.Status,
				"conclusion": step.Conclusion, "number": step.Number,
			})
		}
		items = append(items, map[string]any{
			"id": job.ID, "name": job.Name, "status": job.Status,
			"conclusion": job.Conclusion, "url": job.HTMLURL,
			"started_at": job.StartedAt, "completed_at": job.CompletedAt,
			"steps": steps,
		})
	}
	out["run_id"] = runID
	out["jobs"] = items
	return marshalResult(out)
}

func issueToMap(issue *prv.Issue) map[string]any {
	author := ""
	if issue.User != nil {
		author = issue.User.Login
	}
	assignees := make([]string, 0, len(issue.Assignees))
	for _, a := range issue.Assignees {
		assignees = append(assignees, a.Login)
	}
	return map[string]any{
		"assignees": assignees,
		"number":    issue.Number, "title": issue.Title, "state": issue.State,
		"body": issue.Body, "author": author, "labels": issue.LabelNames(),
		"url": issue.HTMLURL, "comments": issue.Comments,
		"created_at": issue.CreatedAt, "updated_at": issue.UpdatedAt,
	}
}

func (r *Runtime) IssuesList(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	page, err := pageArg(args, "cursor")
	if err != nil {
		return nil, err
	}
	state, _ := args["state"].(string)
	if state == "" {
		state = "open"
	}
	labels, err := stringListArg(args, "labels")
	if err != nil {
		return nil, err
	}
	resp, err := prv.ListIssues(ctx, token, owner, repo, state, labels, page)
	if err != nil {
		return nil, err
	}
	issues := make([]map[string]any, 0, len(resp.Items))
	for _, item := range resp.Items {
		issue := item
		if !issue.IsPullRequest() {
			issues = append(issues, issueToMap(&issue))
		}
	}
	out["issues"] = issues
	out["total_count"] = resp.TotalCount
	out["cursor"] = ""
	if len(resp.Items) == 30 {
		out["cursor"] = strconv.Itoa(page + 1)
	}
	out["has_more"] = out["cursor"] != ""
	return marshalResult(out)
}

func (r *Runtime) IssuesRead(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	issue, err := prv.GetIssue(ctx, token, owner, repo, number)
	if err != nil {
		return nil, err
	}
	if issue.IsPullRequest() {
		return nil, fmt.Errorf("issue #%d is a pull request; use github.pr.read({number: %d}) instead", number, number)
	}
	for k, v := range issueToMap(issue) {
		out[k] = v
	}
	return marshalResult(out)
}

func (r *Runtime) IssuesCreate(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	title, _ := args["title"].(string)
	if strings.TrimSpace(title) == "" {
		return nil, fmt.Errorf("title is required")
	}
	body, _ := args["body"].(string)
	labels, err := stringListArg(args, "labels")
	if err != nil {
		return nil, err
	}
	issue, err := prv.CreateIssue(ctx, token, owner, repo, prv.CreateIssueInput{Title: title, Body: body, Labels: labels})
	if err != nil {
		return nil, err
	}
	for k, v := range issueToMap(issue) {
		out[k] = v
	}
	return marshalResult(out)
}

func (r *Runtime) IssuesComment(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	body, _ := args["body"].(string)
	if strings.TrimSpace(body) == "" {
		return nil, fmt.Errorf("body is required")
	}
	comment, err := prv.CreateIssueComment(ctx, token, owner, repo, number, body)
	if err != nil {
		return nil, err
	}
	out["comment"] = map[string]any{
		"id": comment.ID, "author": comment.Author, "body": comment.Body,
		"url": comment.URL, "created_at": comment.CreatedAt,
	}
	return marshalResult(out)
}

func (r *Runtime) Branch(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	branch, _ := args["branch"].(string)
	if strings.TrimSpace(branch) == "" {
		return nil, fmt.Errorf("branch is required")
	}
	found, err := prv.GetBranch(ctx, token, owner, repo, branch)
	if err != nil {
		if errors.Is(err, prv.ErrNotFound) {
			return nil, fmt.Errorf("branch %q was not found on GitHub; push it before opening a pull request", branch)
		}
		return nil, err
	}
	out["branch"] = map[string]any{
		"name": found.Name, "sha": found.Commit.SHA, "protected": found.Protected,
	}
	return marshalResult(out)
}

func (r *Runtime) PrFiles(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	cursor, _ := args["cursor"].(string)
	files, err := pulls.Files(ctx, owner, repo, number, cursor)
	if err != nil {
		return nil, err
	}
	out["number"] = number
	out["cursor"] = files.Cursor
	out["has_more"] = files.HasMore
	items := make([]map[string]any, 0, len(files.Files))
	for _, f := range files.Files {
		items = append(items, map[string]any{
			"filename": f.Filename, "status": f.Status,
			"additions": f.Additions, "deletions": f.Deletions,
		})
	}
	out["files"] = items
	return marshalResult(out)
}

func (r *Runtime) PrDiff(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	path, _ := args["path"].(string)
	if strings.TrimSpace(path) == "" {
		return nil, fmt.Errorf("path is required")
	}
	diff, err := pulls.FileDiff(ctx, owner, repo, number, path)
	if err != nil {
		return nil, err
	}
	out["number"] = number
	out["filename"] = diff.Filename
	out["too_large"] = diff.TooLarge
	out["url"] = diff.Url
	parsed := diff.GetParsedDiff()
	if parsed == nil {
		out["diff"] = ""
		out["added"] = 0
		out["removed"] = 0
	} else {
		lines := make([]map[string]any, 0, len(parsed.GetLines()))
		for _, line := range parsed.GetLines() {
			lines = append(lines, map[string]any{
				"kind": line.GetKind().String(), "text": line.GetText(),
				"old_no": line.GetOldNo(), "new_no": line.GetNewNo(),
			})
		}
		out["diff"] = lines
		out["added"] = parsed.GetAdded()
		out["removed"] = parsed.GetRemoved()
	}
	return marshalResult(out)
}
