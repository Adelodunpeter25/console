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

// prWrite is the shared setup of the pull-request writes below.
func (r *Runtime) prWrite(args map[string]any) (owner, repo string, number uint32, out map[string]any, err error) {
	if owner, repo, out, err = r.repoTarget(args); err != nil {
		return
	}
	if number, err = prNumberArg(args); err != nil {
		return
	}
	out["number"] = number
	return
}

func (r *Runtime) PrUpdateBranch(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, number, out, err := r.prWrite(args)
	if err != nil {
		return nil, err
	}
	expected, _ := args["expected_head"].(string)
	if err := pulls.UpdateBranch(ctx, owner, repo, number, expected); err != nil {
		return nil, err
	}
	out["update_requested"] = true
	out["note"] = "GitHub merges the base branch in the background; pr.read shows the new head shortly. Pull before pushing to this branch again."
	return marshalResult(out)
}

func (r *Runtime) PrReview(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, number, out, err := r.prWrite(args)
	if err != nil {
		return nil, err
	}
	event, _ := args["event"].(string)
	event = strings.ToUpper(event)
	body, _ := args["body"].(string)
	switch event {
	case "APPROVE":
	case "REQUEST_CHANGES", "COMMENT":
		if strings.TrimSpace(body) == "" {
			return nil, fmt.Errorf("body is required to request changes or comment")
		}
	default:
		return nil, fmt.Errorf("event must be approve, request_changes or comment")
	}
	review, err := pulls.Review(ctx, owner, repo, number, event, body)
	if err != nil {
		return nil, err
	}
	out["review"] = map[string]any{"id": review.ID, "state": review.State, "url": review.URL}
	return marshalResult(out)
}

func (r *Runtime) PrRequestReviewers(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, number, out, err := r.prWrite(args)
	if err != nil {
		return nil, err
	}
	users, err := stringListArg(args, "reviewers")
	if err != nil {
		return nil, err
	}
	teams, err := stringListArg(args, "team_reviewers")
	if err != nil {
		return nil, err
	}
	if len(users)+len(teams) == 0 {
		return nil, fmt.Errorf("pass reviewers or team_reviewers")
	}
	if err := pulls.RequestReviewers(ctx, owner, repo, number, users, teams); err != nil {
		return nil, err
	}
	out["requested_reviewers"], out["requested_teams"] = users, teams
	return marshalResult(out)
}

func (r *Runtime) IssuesUpdate(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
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
	in := prv.UpdateIssueInput{}
	in.Title, _ = args["title"].(string)
	if body, ok := args["body"].(string); ok {
		in.Body = &body
	}
	in.State, _ = args["state"].(string)
	in.StateReason, _ = args["state_reason"].(string)
	if in.Labels, err = stringListArg(args, "labels"); err != nil {
		return nil, err
	}
	if in.Assignees, err = stringListArg(args, "assignees"); err != nil {
		return nil, err
	}
	if in.Title == "" && in.Body == nil && in.State == "" && in.StateReason == "" && in.Labels == nil && in.Assignees == nil {
		return nil, fmt.Errorf("nothing to change; pass title, body, state, labels or assignees")
	}
	current, err := prv.GetIssue(ctx, token, owner, repo, number)
	if err != nil {
		return nil, err
	}
	if current.IsPullRequest() {
		return nil, fmt.Errorf("issue #%d is a pull request; use github.pr.update({number: %d}) instead", number, number)
	}
	issue, err := prv.UpdateIssue(ctx, token, owner, repo, number, in)
	if err != nil {
		return nil, err
	}
	for k, v := range issueToMap(issue) {
		out[k] = v
	}
	return marshalResult(out)
}

func (r *Runtime) CiDispatch(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	workflow, err := requiredArgString(args, "workflow")
	if err != nil {
		return nil, err
	}
	ref, err := requiredArgString(args, "ref")
	if err != nil {
		return nil, err
	}
	inputs, ok := args["inputs"].(map[string]any)
	if _, present := args["inputs"]; present && !ok {
		return nil, fmt.Errorf("inputs must be an object")
	}
	if err := prv.DispatchWorkflow(ctx, token, owner, repo, workflow, ref, inputs); err != nil {
		return nil, err
	}
	out["workflow"], out["ref"], out["dispatched"] = workflow, ref, true
	out["note"] = "The run appears after a few seconds; find it with ci.runs({workflow, branch})."
	return marshalResult(out)
}

func releaseToMap(release *prv.Release, detail bool) map[string]any {
	out := map[string]any{
		"tag": release.TagName, "name": release.Name, "draft": release.Draft,
		"prerelease": release.Prerelease, "url": release.URL, "published_at": release.PublishedAt,
	}
	if !detail {
		return out
	}
	assets := make([]map[string]any, 0, len(release.Assets))
	for _, a := range release.Assets {
		assets = append(assets, map[string]any{"name": a.Name, "size": a.Size, "downloads": a.Downloads, "url": a.URL})
	}
	out["body"], out["assets"] = release.Body, assets
	return out
}

func (r *Runtime) ReleasesList(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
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
	releases, err := prv.ListReleases(ctx, token, owner, repo, page)
	if err != nil {
		return nil, err
	}
	items := make([]map[string]any, 0, len(releases))
	for i := range releases {
		items = append(items, releaseToMap(&releases[i], false))
	}
	out["releases"], out["cursor"] = items, ""
	if len(releases) == 30 {
		out["cursor"] = strconv.Itoa(page + 1)
	}
	out["has_more"] = out["cursor"] != ""
	return marshalResult(out)
}

func (r *Runtime) ReleasesRead(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	tag, _ := args["tag"].(string)
	release, err := prv.GetRelease(ctx, token, owner, repo, tag)
	if err != nil {
		if errors.Is(err, prv.ErrNotFound) {
			return nil, fmt.Errorf("no such release, or the token has no access to the repository")
		}
		return nil, err
	}
	for k, v := range releaseToMap(release, true) {
		out[k] = v
	}
	return marshalResult(out)
}
