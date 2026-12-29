// Reviews, reviewer requests, branch updates, issue edits and releases.
package github

import (
	"context"
	"fmt"
	"net/url"
	"strconv"
)

// GetCommitSHA expands any commit reference, such as a short SHA, to the full
// SHA.
func GetCommitSHA(ctx context.Context, token, owner, repo, ref string) (string, error) {
	var out struct {
		SHA string `json:"sha"`
	}
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/commits/%s", owner, repo, url.PathEscape(ref)), nil, &out); err != nil {
		return "", fmt.Errorf("Could not find commit %q on GitHub; push it first: %w", ref, err)
	}
	return out.SHA, nil
}

// UpdatePullRequestBranch merges the base branch into a PR's head branch.
// GitHub does it in the background.
func UpdatePullRequestBranch(ctx context.Context, token, owner, repo string, number uint32, expectedHead string) error {
	body := map[string]any{}
	if expectedHead != "" {
		body["expected_head_sha"] = expectedHead
	}
	return restWrite(ctx, token, "PUT", fmt.Sprintf("/repos/%s/%s/pulls/%d/update-branch", owner, repo, number), body, nil)
}

// PostedReview is the useful part of a submitted review.
type PostedReview struct {
	ID    int64  `json:"id"`
	State string `json:"state"`
	URL   string `json:"html_url"`
}

// SubmitReview submits one review. event is APPROVE, REQUEST_CHANGES or
// COMMENT.
func SubmitReview(ctx context.Context, token, owner, repo string, number uint32, event, body string) (*PostedReview, error) {
	payload := map[string]any{"event": event}
	if body != "" {
		payload["body"] = body
	}
	var out PostedReview
	if err := restWrite(ctx, token, "POST", fmt.Sprintf("/repos/%s/%s/pulls/%d/reviews", owner, repo, number), payload, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// RequestReviewers asks users and teams (by slug) to review a PR.
func RequestReviewers(ctx context.Context, token, owner, repo string, number uint32, users, teams []string) error {
	body := map[string]any{}
	if len(users) > 0 {
		body["reviewers"] = users
	}
	if len(teams) > 0 {
		body["team_reviewers"] = teams
	}
	return restWrite(ctx, token, "POST", fmt.Sprintf("/repos/%s/%s/pulls/%d/requested_reviewers", owner, repo, number), body, nil)
}

// UpdateIssueInput carries only the fields to change. A non-nil empty Labels or
// Assignees clears that list.
type UpdateIssueInput struct {
	Title       string
	Body        *string
	State       string
	StateReason string
	Labels      []string
	Assignees   []string
}

// UpdateIssue edits, closes or reopens one issue.
func UpdateIssue(ctx context.Context, token, owner, repo string, number uint32, in UpdateIssueInput) (*Issue, error) {
	body := map[string]any{}
	if in.Title != "" {
		body["title"] = in.Title
	}
	if in.Body != nil {
		body["body"] = *in.Body
	}
	if in.State != "" {
		body["state"] = in.State
	}
	if in.StateReason != "" {
		body["state_reason"] = in.StateReason
	}
	if in.Labels != nil {
		body["labels"] = in.Labels
	}
	if in.Assignees != nil {
		body["assignees"] = in.Assignees
	}
	var out Issue
	if err := restWrite(ctx, token, "PATCH", fmt.Sprintf("/repos/%s/%s/issues/%d", owner, repo, number), body, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Release is one published or draft release.
type Release struct {
	TagName     string `json:"tag_name"`
	Name        string `json:"name"`
	Body        string `json:"body"`
	Draft       bool   `json:"draft"`
	Prerelease  bool   `json:"prerelease"`
	URL         string `json:"html_url"`
	PublishedAt string `json:"published_at"`
	Assets      []struct {
		Name      string `json:"name"`
		Size      int64  `json:"size"`
		Downloads int    `json:"download_count"`
		URL       string `json:"browser_download_url"`
	} `json:"assets"`
}

// ListReleases reads one page of releases, newest first.
func ListReleases(ctx context.Context, token, owner, repo string, page int) ([]Release, error) {
	q := url.Values{"per_page": {"30"}, "page": {strconv.Itoa(page)}}
	var out []Release
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/releases", owner, repo), q, &out); err != nil {
		return nil, err
	}
	return out, nil
}

// GetRelease reads the release for a tag, or the latest one when tag is empty.
func GetRelease(ctx context.Context, token, owner, repo, tag string) (*Release, error) {
	path := fmt.Sprintf("/repos/%s/%s/releases/latest", owner, repo)
	if tag != "" {
		path = fmt.Sprintf("/repos/%s/%s/releases/tags/%s", owner, repo, url.PathEscape(tag))
	}
	var out Release
	if err := restGet(ctx, token, path, nil, &out); err != nil {
		return nil, err
	}
	return &out, nil
}
