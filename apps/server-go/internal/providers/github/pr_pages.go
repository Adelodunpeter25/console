// Follow-up pages for the lists a pull-request read would otherwise cut off:
// a head commit's checks and a long review thread's comments.
package github

import "context"

type pageInfo struct {
	EndCursor   string
	HasNextPage bool
}

type checkNode struct {
	TypeName   string `json:"__typename"`
	Name       string
	Status     string
	Conclusion *string
	DetailsUrl string
	TargetUrl  string
	State      string
}

const checkFields = `nodes {
	__typename
	... on CheckRun { name status conclusion detailsUrl }
	... on StatusContext { name: context state targetUrl }
} pageInfo { endCursor hasNextPage }`

type threadComment struct {
	Author    *struct{ Login string }
	Body      string
	CreatedAt string
}

// maxExtraPages keeps a pathological pull request from looping forever.
const maxExtraPages = 9

func fetchMoreChecks(ctx context.Context, token, owner, repo, oid, after string) ([]checkNode, error) {
	query := `query($owner: String!, $name: String!, $oid: GitObjectID!, $after: String!) {
		repository(owner: $owner, name: $name) {
			object(oid: $oid) { ... on Commit { statusCheckRollup { contexts(first: 100, after: $after) { ` + checkFields + ` } } } }
		}
	}`
	var all []checkNode
	for range maxExtraPages {
		var out struct {
			Repository struct {
				Object *struct {
					StatusCheckRollup *struct {
						Contexts struct {
							Nodes    []checkNode
							PageInfo pageInfo
						}
					}
				}
			}
		}
		if err := graphqlRequest(ctx, token, query, map[string]any{"owner": owner, "name": repo, "oid": oid, "after": after}, &out); err != nil {
			return nil, err
		}
		object := out.Repository.Object
		if object == nil || object.StatusCheckRollup == nil {
			break
		}
		contexts := object.StatusCheckRollup.Contexts
		all = append(all, contexts.Nodes...)
		if !contexts.PageInfo.HasNextPage {
			break
		}
		after = contexts.PageInfo.EndCursor
	}
	return all, nil
}

func fetchMoreThreadComments(ctx context.Context, token, threadID, after string) ([]threadComment, error) {
	query := `query($id: ID!, $after: String!) {
		node(id: $id) { ... on PullRequestReviewThread {
			comments(first: 100, after: $after) { nodes { author { login } body createdAt } pageInfo { endCursor hasNextPage } }
		} }
	}`
	var all []threadComment
	for range maxExtraPages {
		var out struct {
			Node *struct {
				Comments struct {
					Nodes    []threadComment
					PageInfo pageInfo
				}
			}
		}
		if err := graphqlRequest(ctx, token, query, map[string]any{"id": threadID, "after": after}, &out); err != nil {
			return nil, err
		}
		if out.Node == nil {
			break
		}
		all = append(all, out.Node.Comments.Nodes...)
		if !out.Node.Comments.PageInfo.HasNextPage {
			break
		}
		after = out.Node.Comments.PageInfo.EndCursor
	}
	return all, nil
}
