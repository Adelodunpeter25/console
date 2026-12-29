package pullrequest

import (
	"context"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
)

// UpdateBranch merges the base branch into a pull request's head branch.
func (s *Service) UpdateBranch(ctx context.Context, owner, repo string, number uint32, expectedHead string) error {
	return s.write(owner, repo, number, func(token string) error {
		return github.UpdatePullRequestBranch(ctx, token, owner, repo, number, expectedHead)
	})
}

// Review submits one review on a pull request.
func (s *Service) Review(ctx context.Context, owner, repo string, number uint32, event, body string) (*github.PostedReview, error) {
	var out *github.PostedReview
	err := s.write(owner, repo, number, func(token string) (err error) {
		out, err = github.SubmitReview(ctx, token, owner, repo, number, event, body)
		return err
	})
	return out, err
}

// RequestReviewers asks users and teams to review a pull request.
func (s *Service) RequestReviewers(ctx context.Context, owner, repo string, number uint32, users, teams []string) error {
	return s.write(owner, repo, number, func(token string) error {
		return github.RequestReviewers(ctx, token, owner, repo, number, users, teams)
	})
}

func (s *Service) write(owner, repo string, number uint32, do func(token string) error) error {
	token, err := prToken()
	if err != nil {
		return err
	}
	if err := do(token); err != nil {
		return err
	}
	s.invalidate(owner, repo)
	s.publishLinkedSessions(owner, repo, number)
	return nil
}
