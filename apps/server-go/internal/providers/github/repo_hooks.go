// Repo webhook management: one hook per repository delivers pull-request,
// review and check events to Console's public webhook ingress.
package github

import (
	"context"
	"fmt"
	"net/http"
	"net/url"
	"strings"
)

var repoHookEvents = []string{"pull_request", "pull_request_review", "pull_request_review_comment", "issue_comment", "check_run", "workflow_run"}

type repoHook struct {
	ID     int64 `json:"id"`
	Config struct {
		URL string `json:"url"`
	} `json:"config"`
}

func repoHookBody(hookURL, secret string) map[string]any {
	return map[string]any{
		"name":   "web",
		"active": true,
		"events": repoHookEvents,
		"config": map[string]any{
			"url":          hookURL,
			"content_type": "json",
			"secret":       secret,
			"insecure_ssl": "0",
		},
	}
}

func repoHooksPath(owner, repo string) string {
	return fmt.Sprintf("/repos/%s/%s/hooks", url.PathEscape(owner), url.PathEscape(repo))
}

// CreateRepoHook registers the Console webhook and returns its GitHub id.
func CreateRepoHook(ctx context.Context, token, owner, repo, hookURL, secret string) (int64, error) {
	var out repoHook
	if err := restWrite(ctx, token, http.MethodPost, repoHooksPath(owner, repo), repoHookBody(hookURL, secret), &out); err != nil {
		return 0, err
	}
	return out.ID, nil
}

// UpdateRepoHook rewrites an existing hook's URL, secret and events.
func UpdateRepoHook(ctx context.Context, token, owner, repo string, id int64, hookURL, secret string) error {
	path := fmt.Sprintf("%s/%d", repoHooksPath(owner, repo), id)
	return restWrite(ctx, token, http.MethodPatch, path, repoHookBody(hookURL, secret), nil)
}

// FindRepoHook returns the id of the hook already pointing at hookURL, or 0.
func FindRepoHook(ctx context.Context, token, owner, repo, hookURL string) (int64, error) {
	var hooks []repoHook
	query := url.Values{"per_page": {"100"}}
	if err := restGet(ctx, token, repoHooksPath(owner, repo), query, &hooks); err != nil {
		return 0, err
	}
	for _, h := range hooks {
		if strings.EqualFold(strings.TrimRight(h.Config.URL, "/"), strings.TrimRight(hookURL, "/")) {
			return h.ID, nil
		}
	}
	return 0, nil
}
