package github

import (
	"context"
	"fmt"
	"strings"
)

// PRStatesMax is how many pull requests one FetchPRStates call may name.
const PRStatesMax = 50

// PRRef names one pull request.
type PRRef struct {
	Owner, Repo string
	Number      uint32
}

// FetchPRStates reads the state (open | closed | merged) of several pull
// requests in one request, in the order given. One that does not exist or is
// not visible to the token comes back empty.
func FetchPRStates(ctx context.Context, token string, refs []PRRef) ([]string, error) {
	if len(refs) > PRStatesMax {
		return nil, fmt.Errorf("too many pull requests in one read (max %d)", PRStatesMax)
	}
	var params, body strings.Builder
	vars := make(map[string]any, 3*len(refs))
	for i, ref := range refs {
		fmt.Fprintf(&params, "$o%d: String!, $r%d: String!, $n%d: Int!, ", i, i, i)
		fmt.Fprintf(&body, "pr%d: repository(owner: $o%d, name: $r%d) { pullRequest(number: $n%d) { state } }\n", i, i, i, i)
		vars[fmt.Sprintf("o%d", i)] = ref.Owner
		vars[fmt.Sprintf("r%d", i)] = ref.Repo
		vars[fmt.Sprintf("n%d", i)] = ref.Number
	}
	query := "query(" + strings.TrimSuffix(params.String(), ", ") + ") {\n" + body.String() + "}"
	var out map[string]*struct {
		PullRequest *struct{ State string } `json:"pullRequest"`
	}
	if err := graphqlDo(ctx, token, query, vars, &out, true); err != nil {
		return nil, err
	}
	states := make([]string, len(refs))
	for i := range refs {
		if repo := out[fmt.Sprintf("pr%d", i)]; repo != nil && repo.PullRequest != nil {
			states[i] = lower(repo.PullRequest.State)
		}
	}
	return states, nil
}
