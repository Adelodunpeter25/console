// GitHub repo webhooks for linked pull requests. One hook per repository
// delivers PR, review and check events to Console's public ingress; matching
// events wake the sessions linked to that PR.
package pullrequest

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"sort"
	"strings"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/webhooks"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// GitHubTopic is the ingress topic GitHub repo hooks post to.
var GitHubTopic = "github_pr"

var (
	hookActive  = "active"
	hookWaiting = "waiting"
	hookFailed  = "failed"

	hookRetryAfter    = 10 * time.Minute
	commentWakeWindow = 30 * time.Second
	deliveryRetention = 7 * 24 * time.Hour
)

// Wake is one session to prompt about PR activity.
type Wake struct {
	SessionID string
	Prompt    string
}

// EnsureRepoHook registers (or repairs) the repo webhook for a repository.
// A missing token or public URL leaves the repo "waiting" so a later pass
// retries; any other failure is recorded and retried after hookRetryAfter.
func (s *Service) EnsureRepoHook(ctx context.Context, owner, repo string) {
	if s.database == nil {
		return
	}
	// Linking registers the hook both inline and from OnLinked; serializing
	// stops the two from each creating one.
	s.hookMu.Lock()
	defer s.hookMu.Unlock()
	owner, repo = strings.ToLower(owner), strings.ToLower(repo)
	db := s.database.Global()

	var hookID int64
	var secret, hookURL, status string
	var updatedAt int64
	err := db.QueryRow(`SELECT hook_id, secret, url, status, updated_at FROM github_repo_hooks
		WHERE repo_owner = ? AND repo_name = ?`, owner, repo).Scan(&hookID, &secret, &hookURL, &status, &updatedAt)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		slog.Warn("read repo hook", "error", err)
		return
	}

	base := ""
	if s.BaseURL != nil {
		base = strings.TrimRight(strings.TrimSpace(s.BaseURL()), "/")
	}
	want := ""
	if base != "" {
		want = base + "/api/webhooks/" + GitHubTopic
	}
	// The first pass per process re-syncs the hook so event list changes
	// reach hooks registered by an older build.
	if _, synced := s.syncedHooks.Load(owner + "/" + repo); status == hookActive && hookURL == want && want != "" && synced {
		return
	}
	if status == hookFailed && hookURL == want && time.Since(time.UnixMilli(updatedAt)) < hookRetryAfter {
		return
	}
	if secret == "" {
		secret = utils.RandomID() + utils.RandomID()
	}
	save := func(id int64, url, st, msg string) {
		_, err := db.Exec(`INSERT INTO github_repo_hooks (repo_owner, repo_name, hook_id, secret, url, status, last_error, updated_at)
			VALUES (?, ?, ?, ?, ?, ?, ?, ?)
			ON CONFLICT (repo_owner, repo_name) DO UPDATE SET hook_id = excluded.hook_id, secret = excluded.secret,
				url = excluded.url, status = excluded.status, last_error = excluded.last_error, updated_at = excluded.updated_at`,
			owner, repo, id, secret, url, st, msg, utils.NowMillis())
		if err != nil {
			slog.Warn("save repo hook", "error", err)
		}
	}

	if want == "" {
		save(hookID, hookURL, hookWaiting, "No public URL yet. Waiting for the tunnel.")
		return
	}
	token, err := prToken()
	if err != nil {
		save(hookID, hookURL, hookWaiting, err.Error())
		return
	}

	if hookID > 0 {
		err = github.UpdateRepoHook(ctx, token, owner, repo, hookID, want, secret)
		if errors.Is(err, github.ErrNotFound) {
			hookID, err = 0, nil
		}
	}
	if err == nil && hookID == 0 {
		hookID, err = github.FindRepoHook(ctx, token, owner, repo, want)
		if err == nil && hookID > 0 {
			err = github.UpdateRepoHook(ctx, token, owner, repo, hookID, want, secret)
		} else if err == nil {
			hookID, err = github.CreateRepoHook(ctx, token, owner, repo, want, secret)
		}
	}
	if err != nil {
		switch {
		case errors.Is(err, github.ErrMissingScope):
			err = errors.New("The GitHub token cannot manage webhooks. Grant admin:repo_hook (classic) or the Webhooks read/write permission (fine-grained).")
		case errors.Is(err, github.ErrNotFound):
			err = errors.New("GitHub would not let the token manage webhooks on this repository. It needs admin access to the repo.")
		}
		save(hookID, want, hookFailed, err.Error())
		slog.Warn("register github repo hook", "repo", owner+"/"+repo, "error", err)
		return
	}
	save(hookID, want, hookActive, "")
	s.syncedHooks.Store(owner+"/"+repo, true)
}

// LinkWithHook links a PR to a session, registers the repo webhook before
// returning, and reports whether events will actually arrive.
func (s *Service) LinkWithHook(ctx context.Context, sessionID, owner, repo string, number uint32) (map[string]any, error) {
	link, err := s.LinkPR(ctx, sessionID, owner, repo, number)
	if err != nil {
		return nil, err
	}
	s.EnsureRepoHook(ctx, owner, repo)
	out := map[string]any{
		"repo_owner": link.RepoOwner, "repo_name": link.RepoName,
		"number": link.Number, "url": link.Url, "linked": true,
	}
	var status string
	var lastErr sql.NullString
	err = s.database.Global().QueryRow(`SELECT status, last_error FROM github_repo_hooks WHERE repo_owner = ? AND repo_name = ?`,
		link.RepoOwner, link.RepoName).Scan(&status, &lastErr)
	switch {
	case err != nil:
		out["events"] = "unknown"
	case status == hookActive:
		out["events"] = "active"
		out["note"] = "This session now wakes on merge or close, requested changes, failing checks and new comments on the PR."
	default:
		out["events"] = status
		out["note"] = "Linked, but the GitHub webhook is not active, so PR events will NOT arrive yet: " + lastErr.String +
			" Console retries on its own; tell the user if this persists."
	}
	return out, nil
}

func (s *Service) ensureHooksForLinks(ctx context.Context) {
	links, err := s.distinctLinks()
	if err != nil {
		return
	}
	seen := map[string]bool{}
	for _, link := range links {
		key := link.owner + "/" + link.repo
		if seen[key] {
			continue
		}
		seen[key] = true
		s.EnsureRepoHook(ctx, link.owner, link.repo)
	}
}

type webhookPayload struct {
	Action     string `json:"action"`
	Repository struct {
		FullName string `json:"full_name"`
	} `json:"repository"`
	Sender struct {
		Login string `json:"login"`
		Type  string `json:"type"`
	} `json:"sender"`
	Issue struct {
		Number      uint32    `json:"number"`
		PullRequest *struct{} `json:"pull_request"`
	} `json:"issue"`
	PullRequest struct {
		Number uint32 `json:"number"`
		Merged bool   `json:"merged"`
	} `json:"pull_request"`
	Review struct {
		State string `json:"state"`
	} `json:"review"`
	WorkflowRun struct {
		HeadSHA string `json:"head_sha"`
	} `json:"workflow_run"`
	CheckRun struct {
		Name       string `json:"name"`
		Conclusion string `json:"conclusion"`
		HeadSHA    string `json:"head_sha"`
		PRs        []struct {
			Number uint32 `json:"number"`
		} `json:"pull_requests"`
	} `json:"check_run"`
}

func headerValue(headers map[string]string, name string) string {
	for k, v := range headers {
		if strings.EqualFold(k, name) {
			return strings.TrimSpace(v)
		}
	}
	return ""
}

// HandleGitHubWebhook verifies a delivery against its repo's secret and
// returns the sessions to wake. Events outside the narrow wake set, the
// connected account's own activity, and redeliveries yield no wakes.
func (s *Service) HandleGitHubWebhook(headers map[string]string, body []byte) ([]Wake, error) {
	if s.database == nil {
		return nil, webhooks.ErrNotFound
	}
	var p webhookPayload
	if err := json.Unmarshal(body, &p); err != nil {
		return nil, webhooks.ErrNotFound
	}
	owner, repo, ok := strings.Cut(strings.ToLower(p.Repository.FullName), "/")
	if !ok {
		return nil, webhooks.ErrNotFound
	}
	db := s.database.Global()
	var secret string
	err := db.QueryRow(`SELECT secret FROM github_repo_hooks WHERE repo_owner = ? AND repo_name = ?`, owner, repo).Scan(&secret)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, webhooks.ErrNotFound
	}
	if err != nil {
		return nil, err
	}
	if !webhooks.VerifySignature(secret, headerValue(headers, "X-Hub-Signature-256"), body) {
		return nil, webhooks.ErrUnauthorized
	}

	if headerValue(headers, "X-GitHub-Event") == "workflow_run" {
		// A run's pusher is usually the connected account, so this event is
		// exempt from the own-activity filter below.
		if p.Action != "completed" || p.WorkflowRun.HeadSHA == "" {
			return nil, nil
		}
		return s.ciWakesForCommit(owner, repo, p.WorkflowRun.HeadSHA), nil
	}

	// A check event's sender is whoever pushed, usually the connected account,
	// and a failing check on their own push is what they want to hear about.
	if headerValue(headers, "X-GitHub-Event") != "check_run" {
		if me, err := github.LoadCredential(); err == nil && me.Username != "" && strings.EqualFold(me.Username, p.Sender.Login) {
			return nil, nil
		}
	}

	var numbers []uint32
	var signal string
	var comment bool
	dedupe := []string{"delivery|" + headerValue(headers, "X-GitHub-Delivery")}
	switch headerValue(headers, "X-GitHub-Event") {
	case "pull_request":
		if p.Action != "closed" {
			return nil, nil
		}
		numbers = []uint32{p.PullRequest.Number}
		signal = "was closed"
		if p.PullRequest.Merged {
			signal = "was merged"
		}
	case "pull_request_review":
		if p.Action != "submitted" || !strings.EqualFold(p.Review.State, "changes_requested") {
			return nil, nil
		}
		numbers = []uint32{p.PullRequest.Number}
		signal = "received a review requesting changes"
	case "pull_request_review_comment", "issue_comment":
		isIssue := headerValue(headers, "X-GitHub-Event") == "issue_comment"
		if p.Action != "created" || p.Sender.Type == "Bot" || (isIssue && p.Issue.PullRequest == nil) {
			return nil, nil
		}
		number := p.PullRequest.Number
		if isIssue {
			number = p.Issue.Number
		}
		numbers = []uint32{number}
		signal = "has a new comment"
		if !isIssue {
			signal = "has a new comment on its diff"
		}
		comment = true
	case "check_run":
		c := p.CheckRun
		if p.Action != "completed" || (c.Conclusion != "failure" && c.Conclusion != "timed_out") {
			return nil, nil
		}
		for _, pr := range c.PRs {
			numbers = append(numbers, pr.Number)
		}
		signal = fmt.Sprintf("has a failing check (%s)", c.Name)
		// One wake per commit, however many of its checks fail.
		dedupe = append(dedupe, checksKey(owner, repo, c.HeadSHA))
	default:
		return nil, nil
	}
	if len(numbers) == 0 {
		return nil, nil
	}
	if !s.claimDeliveries(dedupe) {
		return nil, nil
	}
	if comment {
		s.queueComment(owner, repo, numbers[0], p.Sender.Login)
		return nil, nil
	}

	var wakes []Wake
	for _, number := range numbers {
		sessions, err := s.linkedSessions(owner, repo, number)
		if err != nil {
			return nil, err
		}
		actor := p.Sender.Login
		if actor == "" {
			actor = "someone"
		}
		prompt := fmt.Sprintf("[GitHub PR activity] PR #%d in %s/%s %s (by %s). Check the PR with the GitHub tools and take the appropriate next step.",
			number, owner, repo, signal, actor)
		for _, session := range sessions {
			wakes = append(wakes, Wake{SessionID: session.Id, Prompt: prompt})
		}
	}
	return wakes, nil
}

type commentBatch struct {
	count  int
	actors map[string]bool
}

// queueComment collects comments on a PR and wakes its sessions once, a
// window after the first one, so a review with many inline comments wakes a
// session once and a late comment is never dropped. Pending batches live in
// memory: a restart inside the window loses that wake.
func (s *Service) queueComment(owner, repo string, number uint32, actor string) {
	key := fmt.Sprintf("%s/%s#%d", owner, repo, number)
	s.commentMu.Lock()
	defer s.commentMu.Unlock()
	if s.comments == nil {
		s.comments = map[string]*commentBatch{}
	}
	batch, pending := s.comments[key]
	if !pending {
		batch = &commentBatch{actors: map[string]bool{}}
		s.comments[key] = batch
		time.AfterFunc(commentWakeWindow, func() { s.flushComments(key, owner, repo, number) })
	}
	batch.count++
	if actor != "" {
		batch.actors[actor] = true
	}
}

func (s *Service) flushComments(key, owner, repo string, number uint32) {
	defer crashreport.Recover()
	s.commentMu.Lock()
	batch := s.comments[key]
	delete(s.comments, key)
	s.commentMu.Unlock()
	if batch == nil || s.Wake == nil {
		return
	}
	sessions, err := s.linkedSessions(owner, repo, number)
	if err != nil {
		slog.Warn("find sessions for comment wake", "error", err)
		return
	}
	var names []string
	for actor := range batch.actors {
		names = append(names, actor)
	}
	sort.Strings(names)
	noun := "comment"
	if batch.count != 1 {
		noun = "comments"
	}
	prompt := fmt.Sprintf("[GitHub PR activity] PR #%d in %s/%s has %d new %s (from %s). Read them with the GitHub tools and respond where needed.",
		number, owner, repo, batch.count, noun, strings.Join(names, ", "))
	for _, session := range sessions {
		s.Wake(Wake{SessionID: session.Id, Prompt: prompt})
	}
}

// ForgetCheckFailure lets a re-run commit wake its linked sessions again,
// which the one-wake-per-commit claim would otherwise swallow.
func (s *Service) ForgetCheckFailure(owner, repo, sha string) {
	if s.database == nil {
		return
	}
	_, _ = s.database.Global().Exec(`DELETE FROM github_webhook_deliveries WHERE key = ?`, checksKey(strings.ToLower(owner), strings.ToLower(repo), sha))
}

func checksKey(owner, repo, sha string) string {
	return fmt.Sprintf("checks|%s/%s|%s", owner, repo, sha)
}

// claimDeliveries records every key and reports false when any was already
// seen, which makes redeliveries and sibling check failures no-ops.
func (s *Service) claimDeliveries(keys []string) bool {
	db := s.database.Global()
	now := time.Now()
	_, _ = db.Exec(`DELETE FROM github_webhook_deliveries WHERE created_at < ?`, now.Add(-deliveryRetention).UnixMilli())
	fresh := true
	for _, key := range keys {
		res, err := db.Exec(`INSERT OR IGNORE INTO github_webhook_deliveries (key, created_at) VALUES (?, ?)`, key, now.UnixMilli())
		if err != nil {
			return false
		}
		if n, _ := res.RowsAffected(); n == 0 {
			fresh = false
		}
	}
	return fresh
}
