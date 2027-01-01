// GraphQL reads for pull requests: one request for a list, one for a
// detail. "Mine" and "review requested" span
// every repo, so they run through GitHub search; a repo's list is a single
// repository.pullRequests query. Selections are trimmed to what screens
// draw — no bodies, no files, no comments in the list.
package github

import (
	"context"
	"fmt"
	"strings"
)

// prSummaryFields is the GraphQL selection shared by list rows and the
// detail query.
const prSummaryFields = `
	number title state isDraft
	author { login }
	updatedAt
	headRefName baseRefName isCrossRepository
	reviewDecision
	additions deletions changedFiles
	url
	repository { owner { login } name }
	commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
`

// ListPageSize is how many pull requests one page of a list holds.
var ListPageSize = 30

// ListPage is one page of a pull-request list. Cursor is GitHub's own end
// cursor, passed back untouched to read the next page.
type ListPage struct {
	Rows    []SummaryData
	Cursor  string
	HasMore bool
}

// ListMine returns PRs the token's account authored, across every repo.
func ListMine(ctx context.Context, token, state, draft, head, base, author, after string) (ListPage, error) {
	return searchList(ctx, token, "author:@me "+stateQualifier(state)+draftQualifier(draft)+filterQualifiers(head, base, author), after)
}

// ListReviewRequested returns PRs where the account's review is requested.
func ListReviewRequested(ctx context.Context, token, state, draft, head, base, author, after string) (ListPage, error) {
	return searchList(ctx, token, "review-requested:@me "+stateQualifier(state)+draftQualifier(draft)+filterQualifiers(head, base, author), after)
}

// ListRepo returns one repository's PRs. It goes through search like the other
// scopes, which is what lets GitHub apply the draft filter itself: filtering a
// page afterwards left pages short and the cursor counting rows that were hidden.
func ListRepo(ctx context.Context, token, owner, repo, state, draft, head, base, author, after string) (ListPage, error) {
	return searchList(ctx, token, "repo:"+owner+"/"+repo+" "+stateQualifier(state)+draftQualifier(draft)+filterQualifiers(head, base, author), after)
}

// searchList fetches one page of a PR search. GitHub's search API is the only
// way to span repos; it is also the most expensive query, so callers cache and
// never retry.
func searchList(ctx context.Context, token, qualifiers, after string) (ListPage, error) {
	var out struct {
		Search struct {
			Nodes []struct {
				Number         uint32
				Title          string
				State          string
				IsDraft        bool
				Author         *struct{ Login string }
				UpdatedAt      string
				HeadRefName    string
				BaseRefName    string
				IsCrossRepository bool
				ReviewDecision *string
				Additions      *uint32
				Deletions      *uint32
				ChangedFiles   uint32
				URL            string
				Repository     struct {
					Owner struct{ Login string }
					Name  string
				}
				Commits struct {
					Nodes []struct {
						Commit struct {
							StatusCheckRollup *struct{ State string }
						}
					}
				}
			} `json:"nodes"`
			PageInfo struct {
				HasNextPage bool
				EndCursor   string
			}
		} `json:"search"`
	}
	query := `query($q: String!, $first: Int!, $after: String) {
		search(query: $q, type: ISSUE, first: $first, after: $after) {
			nodes { ... on PullRequest {` + prSummaryFields + `} }
			pageInfo { hasNextPage endCursor }
		}
	}`
	vars := map[string]any{"q": "is:pr sort:updated-desc " + qualifiers, "first": ListPageSize}
	if after != "" {
		vars["after"] = after
	}
	if err := graphqlRequest(ctx, token, query, vars, &out); err != nil {
		return ListPage{}, err
	}
	rows := make([]SummaryData, 0, len(out.Search.Nodes))
	for _, n := range out.Search.Nodes {
		row := SummaryData{
			Number: n.Number, Title: n.Title, State: lower(n.State), IsDraft: n.IsDraft,
			Author: loginOf(n.Author), UpdatedAt: n.UpdatedAt,
			HeadRefName: n.HeadRefName, BaseRefName: n.BaseRefName, IsCrossRepository: n.IsCrossRepository,
			ChangedFiles: n.ChangedFiles, URL: n.URL,
			Owner: n.Repository.Owner.Login, Repo: n.Repository.Name,
		}
		if n.ReviewDecision != nil {
			row.ReviewDecision = *n.ReviewDecision
		}
		if n.Additions != nil {
			row.Additions, row.HasAdditions = *n.Additions, true
		}
		if n.Deletions != nil {
			row.Deletions, row.HasDeletions = *n.Deletions, true
		}
		if len(n.Commits.Nodes) > 0 && n.Commits.Nodes[0].Commit.StatusCheckRollup != nil {
			row.RollupState = n.Commits.Nodes[0].Commit.StatusCheckRollup.State
		}
		rows = append(rows, row)
	}
	return ListPage{Rows: rows, Cursor: out.Search.PageInfo.EndCursor, HasMore: out.Search.PageInfo.HasNextPage}, nil
}

// FetchPRDetail reads one PR's full detail: the summary fields plus body,
// mergeability, check runs, the latest review per reviewer, and the last
// page of top-level comments. Files are fetched by pr_rest.go instead.
func FetchPRDetail(ctx context.Context, token, owner, repo string, number uint32) (*DetailData, error) {
	var out struct {
		Repository struct {
			PullRequest *struct {
				ID               string
				Number           uint32
				Title            string
				State            string
				IsDraft          bool
				Author           *struct{ Login string }
				UpdatedAt        string
				HeadRefName      string
				BaseRefName      string
				IsCrossRepository bool
				ReviewDecision   *string
				Additions        *uint32
				Deletions        *uint32
				ChangedFiles     uint32
				URL              string
				Body             string
				HeadRefOid       string
				Mergeable        string
				MergeStateStatus string
				Repository       struct {
					Owner struct{ Login string }
					Name  string
				}
				Commits struct {
					Nodes []struct {
						Commit struct {
							StatusCheckRollup *struct {
								State    string
								Contexts struct {
									Nodes    []checkNode `json:"nodes"`
									PageInfo pageInfo    `json:"pageInfo"`
								}
							}
						}
					} `json:"nodes"`
				}
				History struct {
					Nodes []struct {
						Commit struct {
							Oid           string
							Message       string
							CommittedDate string
							Author        *struct {
								Name string
								User *struct{ Login string }
							}
							StatusCheckRollup *struct{ State string }
						}
					} `json:"nodes"`
				} `json:"history"`
				Reviews struct {
					Nodes []struct {
						Author      *struct{ Login string }
						State       string
						SubmittedAt string
						Body        string
					} `json:"nodes"`
				} `json:"reviews"`
				Comments struct {
					Nodes []struct {
						Author    *struct{ Login string }
						Body      string
						CreatedAt string
					} `json:"nodes"`
					PageInfo struct {
						StartCursor     string
						HasPreviousPage bool
					} `json:"pageInfo"`
				} `json:"comments"`
			} `json:"pullRequest"`
		} `json:"repository"`
	}
	query := fmt.Sprintf(`query($owner: String!, $name: String!, $number: Int!) {
		repository(owner: $owner, name: $name) {
			pullRequest(number: $number) {
				id
				%s
				body
				headRefOid
				mergeable
				mergeStateStatus
				commits(last: 1) { nodes { commit {
					statusCheckRollup {
						state
						contexts(first: 100) { %s }
					}
				} } }
				history: commits(last: 100) { nodes { commit {
					oid message committedDate author { name user { login } }
					statusCheckRollup { state }
				} } }
				reviews(last: 100) { nodes { author { login } state submittedAt body } }
				comments(last: 30) { nodes { author { login } body createdAt }
					pageInfo { startCursor hasPreviousPage } }
			}
		}
	}`, prSummaryFields, checkFields)
	if err := graphqlRequest(ctx, token, query, map[string]any{"owner": owner, "name": repo, "number": number}, &out); err != nil {
		return nil, err
	}
	pr := out.Repository.PullRequest
	if pr == nil {
		return nil, ErrNotFound
	}

	detail := &DetailData{
		ID:               pr.ID,
		Body:             pr.Body,
		HeadRefOid:       pr.HeadRefOid,
		Mergeable:        pr.Mergeable,
		MergeStateStatus: pr.MergeStateStatus,
	}
	detail.Summary = SummaryData{
		Number: pr.Number, Title: pr.Title, State: lower(pr.State), IsDraft: pr.IsDraft,
		Author: loginOf(pr.Author), UpdatedAt: pr.UpdatedAt,
		HeadRefName: pr.HeadRefName, BaseRefName: pr.BaseRefName, IsCrossRepository: pr.IsCrossRepository,
		ChangedFiles: pr.ChangedFiles, URL: pr.URL,
		Owner: pr.Repository.Owner.Login, Repo: pr.Repository.Name,
	}
	if pr.ReviewDecision != nil {
		detail.Summary.ReviewDecision = *pr.ReviewDecision
	}
	if pr.Additions != nil {
		detail.Summary.Additions, detail.Summary.HasAdditions = *pr.Additions, true
	}
	if pr.Deletions != nil {
		detail.Summary.Deletions, detail.Summary.HasDeletions = *pr.Deletions, true
	}
	if len(pr.Commits.Nodes) > 0 {
		rollup := pr.Commits.Nodes[0].Commit.StatusCheckRollup
		if rollup != nil {
			detail.Summary.RollupState = rollup.State
			nodes := rollup.Contexts.Nodes
			if rollup.Contexts.PageInfo.HasNextPage {
				rest, err := fetchMoreChecks(ctx, token, owner, repo, pr.HeadRefOid, rollup.Contexts.PageInfo.EndCursor)
				if err != nil {
					return nil, err
				}
				nodes = append(nodes, rest...)
			}
			for _, c := range nodes {
				check := CheckData{Name: c.Name, Status: lower(c.Status), URL: c.DetailsUrl}
				if check.URL == "" {
					check.URL = c.TargetUrl
				}
				if c.TypeName == "StatusContext" {
					// Status contexts have no separate status/conclusion: the
					// state is the outcome (success | failure | pending).
					check.Status = lower(c.State)
					check.Conclusion = lower(c.State)
				} else if c.Conclusion != nil {
					check.Conclusion = lower(*c.Conclusion)
				}
				detail.Checks = append(detail.Checks, check)
			}
		}
	}
	for _, n := range pr.History.Nodes {
		c := n.Commit
		// messageHeadline arrives already shortened with an ellipsis.
		headline, _, _ := strings.Cut(c.Message, "\n")
		commit := CommitData{SHA: c.Oid, Message: headline, CommittedAt: c.CommittedDate}
		if c.Author != nil {
			if commit.Author = loginOf(c.Author.User); commit.Author == "" {
				commit.Author = c.Author.Name
			}
		}
		if c.StatusCheckRollup != nil {
			commit.RollupState = c.StatusCheckRollup.State
		}
		detail.Commits = append(detail.Commits, commit)
	}
	for _, r := range pr.Reviews.Nodes {
		detail.Reviews = append(detail.Reviews, ReviewData{
			Author: loginOf(r.Author), State: r.State, SubmittedAt: r.SubmittedAt, Body: r.Body,
		})
	}
	for _, c := range pr.Comments.Nodes {
		detail.Comments = append(detail.Comments, CommentData{
			Author: loginOf(c.Author), Body: c.Body, CreatedAt: c.CreatedAt,
		})
	}
	detail.CommentsCursor = pr.Comments.PageInfo.StartCursor
	detail.CommentsHasMore = pr.Comments.PageInfo.HasPreviousPage
	return detail, nil
}

func loginOf(a *struct{ Login string }) string {
	if a == nil {
		return ""
	}
	return a.Login
}

func lower(s string) string { return strings.ToLower(s) }

// stateQualifier maps the API's state filter onto search syntax; default open.
func stateQualifier(state string) string {
	switch state {
	case "closed":
		return "is:closed"
	case "merged":
		return "is:merged"
	case "all":
		return ""
	default:
		return "is:open"
	}
}

// filterQualifiers turns the agent's branch and author filters into GitHub
// search qualifiers. head takes a bare branch name, as search expects.
func filterQualifiers(head, base, author string) string {
	var b strings.Builder
	if head != "" {
		b.WriteString(" head:" + head)
	}
	if base != "" {
		b.WriteString(" base:" + base)
	}
	if author != "" {
		b.WriteString(" author:" + author)
	}
	return b.String()
}

func draftQualifier(draft string) string {
	switch draft {
	case "true":
		return " draft:true"
	case "false":
		return " draft:false"
	default:
		return ""
	}
}
