package pullrequest

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// prLink is one stored session <-> PR key. "dismissed" is a tombstone: it keeps
// a PR the user unlinked from being silently re-added by branch discovery.
type prLink struct {
	Owner, Repo string
	Number      uint32
	URL         string
	Source      string
}

// linkPR records a link. A dismissed row is kept unless the caller explicitly
// asks to override it (a manual re-link).
func (s *Service) linkPR(sessionID string, link prLink, override bool) error {
	if s.database == nil || sessionID == "" {
		return nil
	}
	owner, repo := strings.ToLower(link.Owner), strings.ToLower(link.Repo)
	var priorSource string
	err := s.database.Global().QueryRow(`
		SELECT source FROM session_pull_requests
		WHERE session_id = ? AND repo_owner = ? AND repo_name = ? AND number = ?`,
		sessionID, owner, repo, link.Number).Scan(&priorSource)
	changed := errors.Is(err, sql.ErrNoRows) || (err == nil && priorSource == "dismissed" && override)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return err
	}
	_, err = s.database.Global().Exec(`
		INSERT INTO session_pull_requests (session_id, repo_owner, repo_name, number, url, source, created_at)
		VALUES (?, ?, ?, ?, ?, ?, ?)
		ON CONFLICT (session_id, repo_owner, repo_name, number) DO UPDATE SET
			url = excluded.url,
			source = excluded.source,
			created_at = excluded.created_at
		WHERE ? OR session_pull_requests.source <> 'dismissed'`,
		sessionID, owner, repo, link.Number, link.URL, link.Source, utils.NowMillis(), override)
	if err != nil {
		return err
	}
	if changed {
		events.Publish(events.EntitySessionPullRequests, sessionID, events.OpUpdated, "")
		if s.OnLinked != nil {
			go s.OnLinked(owner, repo)
		}
	}
	return nil
}

// storedLinks reads every non-dismissed link of a session, newest first.
func (s *Service) storedLinks(sessionID string) ([]prLink, error) {
	if s.database == nil {
		return nil, nil
	}
	rows, err := s.database.Global().Query(`
		SELECT repo_owner, repo_name, number, url, source
		FROM session_pull_requests
		WHERE session_id = ? AND source <> 'dismissed'
		ORDER BY created_at DESC`, sessionID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []prLink
	for rows.Next() {
		var link prLink
		if err := rows.Scan(&link.Owner, &link.Repo, &link.Number, &link.URL, &link.Source); err != nil {
			return nil, err
		}
		out = append(out, link)
	}
	return out, rows.Err()
}

// unlinkPR turns a live link into a tombstone. Unlinking an already dismissed
// PR is a no-op.
func (s *Service) unlinkPR(sessionID, owner, repo string, number uint32) (bool, error) {
	if s.database == nil {
		return false, errors.New("Pull-request links are unavailable.")
	}
	res, err := s.database.Global().Exec(`
		UPDATE session_pull_requests SET source = 'dismissed'
		WHERE session_id = ? AND repo_owner = ? AND repo_name = ? AND number = ? AND source <> 'dismissed'`,
		sessionID, strings.ToLower(owner), strings.ToLower(repo), number)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		events.Publish(events.EntitySessionPullRequests, sessionID, events.OpUpdated, "")
	}
	return n > 0, nil
}

func (s *Service) publishLinkedSessions(owner, repo string, number uint32) {
	sessions, err := s.linkedSessions(owner, repo, number)
	if err != nil {
		slog.Warn("find sessions linked to pull request", "error", err)
		return
	}
	for _, session := range sessions {
		events.Publish(events.EntitySessionPullRequests, session.Id, events.OpUpdated, "")
	}
}

// linkedSessions reads the sessions attached to one PR, skipping deleted ones.
func (s *Service) linkedSessions(owner, repo string, number uint32) ([]*consolev1.LinkedSession, error) {
	if s.database == nil {
		return nil, nil
	}
	rows, err := s.database.Global().Query(`
		SELECT s.id, s.title, s.settled_at
		FROM session_pull_requests p JOIN sessions s ON s.id = p.session_id
		WHERE p.repo_owner = ? AND p.repo_name = ? AND p.number = ?
		  AND p.source <> 'dismissed' AND s.deleted_at IS NULL
		ORDER BY p.created_at DESC`, strings.ToLower(owner), strings.ToLower(repo), number)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*consolev1.LinkedSession
	for rows.Next() {
		var id, title string
		var settled sql.NullInt64
		if err := rows.Scan(&id, &title, &settled); err != nil {
			return nil, err
		}
		link := &consolev1.LinkedSession{Id: id, Title: title}
		if settled.Valid {
			value := settled.Int64
			link.SettledAt = &value
		}
		out = append(out, link)
	}
	return out, rows.Err()
}

// LinkedSessions returns the sessions attached to a PR, excluding deleted ones.
func (s *Service) LinkedSessions(owner, repo string, number uint32) ([]*consolev1.LinkedSession, error) {
	return s.linkedSessions(owner, repo, number)
}

// SessionPullRequests returns a session's active linked PRs with live summaries.
// Merged and closed PRs are omitted by the server: once work is done, the chat
// chip row should not keep showing it. A PR whose GitHub read fails is omitted
// too, since clients cannot render its state.
func (s *Service) SessionPullRequests(ctx context.Context, sessionID string) (*consolev1.SessionPullRequestsResponse, error) {
	links, err := s.storedLinks(sessionID)
	if err != nil {
		return nil, err
	}
	if err := s.discoverBranchPR(ctx, sessionID); err == nil {
		links, err = s.storedLinks(sessionID)
		if err != nil {
			return nil, err
		}
	}
	out := &consolev1.SessionPullRequestsResponse{}
	for _, link := range links {
		item := &consolev1.LinkedPullRequest{
			RepoOwner: link.Owner, RepoName: link.Repo,
			Number: link.Number, Url: link.URL, Source: link.Source,
		}
		detail, err := s.Detail(ctx, link.Owner, link.Repo, link.Number)
		if err != nil || detail.Summary == nil {
			continue
		}
		if detail.Summary.State != "open" && !detail.Summary.IsDraft {
			continue
		}
		item.Summary = detail.Summary
		out.PullRequests = append(out.PullRequests, item)
	}
	return out, nil
}

// LinkPR attaches an existing PR to a session manually.
func (s *Service) LinkPR(ctx context.Context, sessionID, owner, repo string, number uint32) (*consolev1.LinkedPullRequest, error) {
	if owner == "" || repo == "" || number == 0 {
		return nil, errors.New("owner, repo and number are required.")
	}
	if _, err := s.Detail(ctx, owner, repo, number); err != nil {
		return nil, err
	}
	url := fmt.Sprintf("https://github.com/%s/%s/pull/%d", owner, repo, number)
	if err := s.linkPR(sessionID, prLink{Owner: owner, Repo: repo, Number: number, URL: url, Source: "manual"}, true); err != nil {
		return nil, err
	}
	return &consolev1.LinkedPullRequest{
		RepoOwner: strings.ToLower(owner), RepoName: strings.ToLower(repo),
		Number: number, Url: url, Source: "manual",
	}, nil
}

// UnlinkPR removes a link from a session, leaving a tombstone behind.
func (s *Service) UnlinkPR(sessionID, owner, repo string, number uint32) (bool, error) {
	return s.unlinkPR(sessionID, owner, repo, number)
}

// branchDiscoveryTTL keeps a "no PR for this branch" result short-lived: a PR
// created just after a request should show up on the next one.
var branchDiscoveryTTL = 10 * time.Second

// discoverBranchPR finds the PR opened from a worktree session's recorded
// branch. It only runs for sessions still on that branch and skips PRs that
// were already closed or merged before the session was created.
func (s *Service) discoverBranchPR(ctx context.Context, sessionID string) error {
	if s.database == nil || sessionID == "" {
		return nil
	}
	var branch, repoDir, projectID sql.NullString
	var createdAt int64
	err := s.database.Global().QueryRow(`
		SELECT worktree_branch, worktree_repo, project_id, created_at FROM sessions WHERE id = ?`,
		sessionID).Scan(&branch, &repoDir, &projectID, &createdAt)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	if err != nil {
		return err
	}
	if !branch.Valid || branch.String == "" || !repoDir.Valid || repoDir.String == "" || !projectID.Valid {
		return nil
	}
	key := fmt.Sprintf("branch|%s|%s", sessionID, branch.String)
	_, err = s.cachedAnyTTL(key, branchDiscoveryTTL, func() (any, error) {
		owner, repo, err := s.ResolveRepo(projectID.String)
		if err != nil {
			return nil, err
		}
		token, err := prToken()
		if err != nil {
			return nil, err
		}
		prs, err := github.FindPRsByHead(ctx, token, owner, repo, branch.String)
		if err != nil {
			return nil, err
		}
		sessionCreated := time.UnixMilli(createdAt)
		for _, pr := range prs {
			if pr.CreatedAt.Before(sessionCreated.Add(-time.Minute)) {
				continue
			}
			if err := s.linkPR(sessionID, prLink{
				Owner: owner, Repo: repo, Number: pr.Number, URL: pr.URL, Source: "branch",
			}, false); err != nil {
				return nil, err
			}
		}
		return true, nil
	})
	return err
}
