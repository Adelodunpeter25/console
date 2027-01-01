// Pull-request read-path coverage: list/detail mapping against an
// httptest GitHub (APIBase + GraphQLBase
// swap), the UNKNOWN-mergeability retry, error mapping with distinct
// messages, token safety, and golden-fixture equality with the shared
// proto/testdata/pull_requests fixtures the other clients decode.
package tests

import (
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	pullrequest "github.com/Adelodunpeter25/console/apps/server-go/internal/services/pull_request"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v3"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	prv "github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/routes"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
)

// graphqlReply is one canned endpoint response: status, extra headers
// (rate-limit counters), and body.
type graphqlReply struct {
	code    int
	headers map[string]string
	body    string
}

func okReply(body string) graphqlReply { return graphqlReply{code: http.StatusOK, body: body} }

// rateLimitedReply is a 403 with an exhausted rate-limit counter.
func rateLimitedReply(body string) graphqlReply {
	return graphqlReply{code: http.StatusForbidden, headers: map[string]string{
		"X-Ratelimit-Remaining": "0", "X-Ratelimit-Reset": "1893456000",
	}, body: body}
}

// newPullRequestEnv spins up an httptest GitHub answering the GraphQL and
// REST reads, points the provider package at it, stores a token, registers
// one project whose origin is github.com/octo/hello, and returns a Fiber
// app with only the pull-request routes plus the service (for tunables).
func newPullRequestEnv(t *testing.T, graphql func(query string) graphqlReply, rest func(path, body string) graphqlReply) (*fiber.App, *pullrequest.Service) {
	t.Helper()

	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var reply graphqlReply
		if strings.HasSuffix(r.URL.Path, "/graphql") {
			var body struct {
				Query     string         `json:"query"`
				Variables map[string]any `json:"variables"`
			}
			_ = json.NewDecoder(r.Body).Decode(&body)
			// The search text and the page cursor travel as variables; the fakes
			// dispatch on one string, so they are appended to the query.
			query := body.Query
			for _, name := range []string{"q", "after"} {
				if value, ok := body.Variables[name].(string); ok {
					query += "\n#" + name + "=" + value
				}
			}
			reply = graphql(query)
		} else {
			raw, _ := io.ReadAll(r.Body)
			reply = rest(r.URL.Path, string(raw))
		}
		for k, v := range reply.headers {
			w.Header().Set(k, v)
		}
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(reply.code)
		_, _ = w.Write([]byte(reply.body))
	}))
	t.Cleanup(server.Close)

	prv.GraphQLBase = server.URL + "/graphql"
	prv.APIBase = server.URL
	t.Cleanup(func() {
		prv.GraphQLBase = "https://api.github.com/graphql"
		prv.APIBase = "https://api.github.com"
	})

	dir := t.TempDir()
	t.Setenv("GITHUB_CREDENTIALS_PATH", filepath.Join(dir, "github-creds.json"))
	if err := prv.SaveCredential(prv.Credential{Token: githubSecret, Username: "octocat", Scopes: []string{"repo"}}); err != nil {
		t.Fatal(err)
	}

	manager, err := db.Open(db.OpenOptions{Path: ":memory:"})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(manager.Close)
	projects := projectssvc.NewProjectService(manager)

	// A registered project whose origin is github.com/octo/hello.
	repoDir := t.TempDir()
	gitInit := func(args ...string) {
		cmd := exec.Command("git", append([]string{"-C", repoDir}, args...)...)
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %s: %s", strings.Join(args, " "), out)
		}
	}
	gitInit("init", "-q")
	gitInit("remote", "add", "origin", "https://github.com/octo/hello.git")
	if _, err := projects.Create(projectssvc.CreateProjectOptions{ID: "p-hello", Name: "hello", Dir: repoDir}); err != nil {
		t.Fatal(err)
	}

	svc := pullrequest.NewService(projects, manager)
	svc.RetryDelay = time.Millisecond
	app := fiber.New()
	routes.RegisterPullRequestRoutes(app, svc)
	return app, svc
}

// --- Canned GitHub responses. ---

const prNode1 = `{
	"number": 12, "title": "Add retry", "state": "OPEN", "isDraft": false,
	"author": {"login": "octocat"}, "updatedAt": "2026-11-01T10:00:00Z",
	"headRefName": "add-retry", "baseRefName": "main", "isCrossRepository": true, "reviewDecision": "APPROVED",
	"additions": 42, "deletions": 7, "changedFiles": 3,
	"url": "https://github.com/octo/hello/pull/12",
	"repository": {"owner": {"login": "octo"}, "name": "hello"},
	"commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "SUCCESS"}}}]}
}`

const prNode2 = `{
	"number": 13, "title": "Fix crash", "state": "OPEN", "isDraft": true,
	"author": {"login": "octocat"}, "updatedAt": "2026-11-02T10:00:00Z",
	"headRefName": "fix-crash", "baseRefName": "main",
	"changedFiles": 1, "url": "https://github.com/octo/hello/pull/13",
	"repository": {"owner": {"login": "octo"}, "name": "hello"},
	"commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "FAILURE"}}}]}
}`

const prSearchResponse = `{"data": {"search": {"nodes": [` + prNode1 + `, ` + prNode2 + `],
	"pageInfo": {"hasNextPage": true, "endCursor": "cur-2"}}}}`

// prSearchLastPage is the page a follow-up cursor returns: one row, nothing after.
const prSearchLastPage = `{"data": {"search": {"nodes": [` + prNode2 + `],
	"pageInfo": {"hasNextPage": false, "endCursor": "cur-3"}}}}`

const prDetailResponse = `{"data": {"repository": {"pullRequest": {
	"number": 12, "title": "Add retry", "state": "OPEN", "isDraft": false,
	"author": {"login": "octocat"}, "updatedAt": "2026-11-01T10:00:00Z",
	"headRefName": "add-retry", "baseRefName": "main", "isCrossRepository": true, "reviewDecision": "APPROVED",
	"additions": 42, "deletions": 7, "changedFiles": 3,
	"url": "https://github.com/octo/hello/pull/12",
	"repository": {"owner": {"login": "octo"}, "name": "hello"},
	"commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "SUCCESS", "contexts": {"nodes": [
		{"__typename": "CheckRun", "name": "ci", "status": "COMPLETED", "conclusion": "SUCCESS", "detailsUrl": "https://example.com/ci"},
		{"__typename": "StatusContext", "name": "docs", "state": "SUCCESS", "targetUrl": "https://example.com/docs"}
	]}}}}]},
	"history": {"nodes": [{"commit": {"oid": "abc123def", "message": "Add retry", "committedDate": "2026-11-01T09:00:00Z",
		"author": {"name": "Octo Cat", "user": {"login": "octocat"}}, "statusCheckRollup": {"state": "SUCCESS"}}}]},
	"body": "Please review.", "headRefOid": "abc123def",
	"mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN",
	"reviews": {"nodes": [{"author": {"login": "octocat"}, "state": "APPROVED", "submittedAt": "2026-11-01T11:00:00Z"}]},
	"comments": {"nodes": [{"author": {"login": "octocat"}, "body": "LGTM", "createdAt": "2026-11-01T12:00:00Z"}],
		"pageInfo": {"startCursor": "cur1", "hasPreviousPage": false}}
}}}}`

const prDetailResponseSameRepo = `{"data": {"repository": {"pullRequest": {
	"number": 12, "title": "Add retry", "state": "OPEN", "isDraft": false,
	"author": {"login": "octocat"}, "updatedAt": "2026-11-01T10:00:00Z",
	"headRefName": "add-retry", "baseRefName": "main", "reviewDecision": "APPROVED",
	"additions": 42, "deletions": 7, "changedFiles": 3,
	"url": "https://github.com/octo/hello/pull/12",
	"repository": {"owner": {"login": "octo"}, "name": "hello"},
	"commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "SUCCESS", "contexts": {"nodes": [
		{"__typename": "CheckRun", "name": "ci", "status": "COMPLETED", "conclusion": "SUCCESS", "detailsUrl": "https://example.com/ci"}
	]}}}}]},
	"history": {"nodes": [{"commit": {"oid": "abc123def", "message": "Add retry", "committedDate": "2026-11-01T09:00:00Z",
		"author": {"name": "Octo Cat", "user": {"login": "octocat"}}, "statusCheckRollup": {"state": "SUCCESS"}}}]},
	"body": "Please review.", "headRefOid": "abc123def",
	"mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN",
	"reviews": {"nodes": [{"author": {"login": "octocat"}, "state": "APPROVED", "submittedAt": "2026-11-01T11:00:00Z"}]},
	"comments": {"nodes": [{"author": {"login": "octocat"}, "body": "LGTM", "createdAt": "2026-11-01T12:00:00Z"}],
		"pageInfo": {"startCursor": "cur1", "hasPreviousPage": false}}
}}}}`

const prThreadsResponse = `{"data": {"repository": {"pullRequest": {"reviewThreads": {
	"nodes": [
		{"id": "T1", "path": "src/retry.go", "line": 2, "startLine": null, "diffSide": "RIGHT", "isResolved": false, "isOutdated": false,
		 "comments": {"nodes": [
			{"author": {"login": "reviewer"}, "body": "Why retry here?", "createdAt": "2026-11-01T13:00:00Z"},
			{"author": {"login": "octocat"}, "body": "Flaky upstream.", "createdAt": "2026-11-01T13:05:00Z"}]}},
		{"id": "T2", "path": "README.md", "line": null, "startLine": null, "diffSide": "LEFT", "isResolved": true, "isOutdated": true,
		 "comments": {"nodes": [{"author": null, "body": "Typo", "createdAt": "2026-11-01T14:00:00Z"}]}}
	],
	"pageInfo": {"endCursor": "t2", "hasNextPage": false}}}}}}`

const prCommentsPageResponse = `{"data": {"repository": {"pullRequest": {"comments": {
	"nodes": [{"author": {"login": "octocat"}, "body": "first!", "createdAt": "2026-10-30T09:00:00Z"}],
	"pageInfo": {"startCursor": "c0", "hasPreviousPage": false}}}}}}`

const prRestRepoResponse = `{"allow_merge_commit": true, "allow_squash_merge": true, "allow_rebase_merge": false}`

const prRestFilesResponse = `[
	{"filename": "src/retry.go", "status": "modified", "additions": 42, "deletions": 7,
	 "patch": "@@ -1,2 +1,2 @@\n-old\n+new"},
	{"filename": "assets/logo.png", "status": "added", "additions": 0, "deletions": 0}
]`

// newFakeGitHub wires the standard fake: GraphQL dispatched on query shape,
// REST on path.
func newFakeGitHub(t *testing.T, detail string) (*fiber.App, *pullrequest.Service) {
	t.Helper()
	return newPullRequestEnv(t,
		func(query string) graphqlReply {
			switch {
			case strings.Contains(query, "#after=cur-2"):
				return okReply(prSearchLastPage)
			case strings.Contains(query, "author:@me"), strings.Contains(query, "review-requested:@me"), strings.Contains(query, "repo:octo/hello"):
				return okReply(prSearchResponse)
			case strings.Contains(query, "reviewThreads("):
				return okReply(prThreadsResponse)
			case strings.Contains(query, "$before"):
				return okReply(prCommentsPageResponse)
			case strings.Contains(query, "pullRequest(number:"):
				return okReply(detail)
			}
			return graphqlReply{code: http.StatusBadRequest, body: `{"errors":[{"message":"unknown query"}]}`}
		},
		func(path, body string) graphqlReply {
			switch {
			case strings.HasSuffix(path, "/repos/octo/hello"):
				return okReply(prRestRepoResponse)
			case strings.HasSuffix(path, "/pulls/12/files"):
				return okReply(prRestFilesResponse)
			}
			return graphqlReply{code: http.StatusNotFound, body: `{"message":"Not Found"}`}
		})
}

// pullRequestsFixture reads a golden fixture from the shared proto/testdata
// directory all three clients decode.
func pullRequestsFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "pull_requests", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

// requireFixtureEqual compares one golden fixture against canonical
// protojson output, or regenerates it when UPDATE_PULL_REQUEST_FIXTURES=1.
// protojson deliberately injects a random space after commas, so both sides
// are compacted before comparing: the check is canonical form, not bytes.
func requireFixtureEqual(t *testing.T, name, got string) {
	t.Helper()
	if os.Getenv("UPDATE_PULL_REQUEST_FIXTURES") == "1" {
		path := filepath.Join("..", "..", "..", "..", "proto", "testdata", "pull_requests", name)
		if err := os.WriteFile(path, []byte(got+"\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	if want := pullRequestsFixture(t, name); got != want {
		t.Errorf("%s mismatch:\n got: %s\nwant: %s", name, got, want)
	}
}

// marshalPRJSON marshals a proto message to compact canonical JSON
// (protojson injects a random space after commas; compactJSON strips it).
func marshalPRJSON(t *testing.T, msg proto.Message) string {
	t.Helper()
	raw, err := protojson.Marshal(msg)
	if err != nil {
		t.Fatal(err)
	}
	return compactJSON(t, raw)
}

// decodePRData re-marshals the decoded envelope data and unmarshals it into
// a proto message (the do helper decodes into generic maps).
func decodePRData(t *testing.T, out map[string]any, msg proto.Message) {
	t.Helper()
	raw, err := json.Marshal(out["data"])
	if err != nil {
		t.Fatal(err)
	}
	if err := (protojson.UnmarshalOptions{DiscardUnknown: true}).Unmarshal(raw, msg); err != nil {
		t.Fatal(err)
	}
}

func TestPullRequestsRepoListAndDetailMatchFixtures(t *testing.T) {
	app, _ := newFakeGitHub(t, prDetailResponse)

	// Repo-scoped list: trimmed rows, computed checks_state/status_label.
	code, out := do(t, app, "GET", "/api/pull-requests?scope=repo&project_id=p-hello", "")
	if code != http.StatusOK || out["success"] != true {
		t.Fatalf("list: %d %v", code, out)
	}
	var list consolev1.PullRequestListResponse
	decodePRData(t, out, &list)
	if len(list.PullRequests) != 2 {
		t.Fatalf("expected 2 rows, got %d", len(list.PullRequests))
	}
	// The first page says another follows, and hands back the cursor for it.
	if !list.HasMore || list.Cursor != "cur-2" {
		t.Fatalf("list paging: has_more=%v cursor=%q", list.HasMore, list.Cursor)
	}
	code, out = do(t, app, "GET", "/api/pull-requests?scope=repo&project_id=p-hello&cursor=cur-2", "")
	if code != http.StatusOK || out["success"] != true {
		t.Fatalf("list page 2: %d %v", code, out)
	}
	var next consolev1.PullRequestListResponse
	decodePRData(t, out, &next)
	if len(next.PullRequests) != 1 || next.HasMore || next.Cursor != "" {
		t.Fatalf("last page: %+v", &next)
	}
	requireFixtureEqual(t, "list.json", marshalPRJSON(t, &list))
	row := list.PullRequests[0]
	if row.Number != 12 || row.State != "open" || row.Author != "octocat" ||
		row.ChecksState != "passing" || row.StatusLabel != "Approved" ||
		row.RepoOwner != "octo" || row.RepoName != "hello" {
		t.Fatalf("row mapping: %+v", row)
	}
	if row.GetAdditions() != 42 || row.GetDeletions() != 7 {
		t.Fatalf("numstat mapping: %+v", row)
	}
	requireFixtureEqual(t, "summary.json", marshalPRJSON(t, row))

	// Detail: computed merge_state, checks, reviews, comments.
	code, out = do(t, app, "GET", "/api/pull-requests/octo/hello/12", "")
	if code != http.StatusOK || out["success"] != true {
		t.Fatalf("detail: %d %v", code, out)
	}
	var detail consolev1.PullRequestDetail
	decodePRData(t, out, &detail)
	if detail.MergeState != "ready" || detail.MergeBlocker != "" {
		t.Fatalf("merge readiness: %q / %q", detail.MergeState, detail.MergeBlocker)
	}
	if detail.HeadRefOid != "abc123def" || detail.Summary.Number != 12 {
		t.Fatalf("detail mapping: %+v", &detail)
	}
	if len(detail.AllowedMergeMethods) != 2 || detail.AllowedMergeMethods[0] != "merge" ||
		detail.AllowedMergeMethods[1] != "squash" {
		t.Fatalf("merge methods: %v", detail.AllowedMergeMethods)
	}
	if len(detail.Checks) != 2 || detail.Checks[0].Name != "ci" || detail.Checks[1].Status != "success" {
		t.Fatalf("checks: %+v", detail.Checks)
	}
	requireFixtureEqual(t, "detail.json", marshalPRJSON(t, &detail))

	// Changed files: one page, patches stripped, cursor/has_more for the next.
	code, out = do(t, app, "GET", "/api/pull-requests/octo/hello/12/files", "")
	if code != http.StatusOK || out["success"] != true {
		t.Fatalf("files: %d %v", code, out)
	}
	var files consolev1.PullRequestFilesResponse
	decodePRData(t, out, &files)
	if len(files.Files) != 2 || files.HasMore || files.Cursor != "" {
		t.Fatalf("files page: %+v", &files)
	}
	requireFixtureEqual(t, "files.json", marshalPRJSON(t, &files))
}

// --- Write path. ---

// prWriteRecorder records what the fake GitHub received.
type prWriteRecorder struct {
	detailReads int
	createBody  map[string]any
	mergeBody   map[string]any
	mergeCalls  int
	readyCalls  int
	deleteCalls int
	deletePath  string
	// Overrides for the canned responses.
	deleteStatus int
	mergeStatus int
	mergeBodyFn string
	detailJSON  string
}

// newPullRequestWriteEnv extends newPullRequestEnv with write endpoints and
// a recorder.
func newPullRequestWriteEnv(t *testing.T, rec *prWriteRecorder) *fiber.App {
	t.Helper()
	if rec.detailJSON == "" {
		rec.detailJSON = prDetailResponse
	}
	app, _ := newPullRequestEnv(t,
		func(query string) graphqlReply {
			switch {
			case strings.Contains(query, "pullRequest(number:"):
				rec.detailReads++
				return okReply(rec.detailJSON)
			case strings.Contains(query, "updatePullRequest"):
				rec.readyCalls++
				return okReply(`{"data":{"updatePullRequest":{"pullRequest":{"isDraft":false}}}}`)
			}
			return graphqlReply{code: http.StatusBadRequest, body: `{"errors":[{"message":"unknown query"}]}`}
		},
		func(path, body string) graphqlReply {
			switch {
			case strings.HasSuffix(path, "/repos/octo/hello"):
				return okReply(prRestRepoResponse)
			case strings.HasSuffix(path, "/pulls/12/files"):
				return okReply(prRestFilesResponse)
			case strings.HasSuffix(path, "/pulls/12"):
				return okReply(`{"number": 12, "state": "closed", "html_url": "https://github.com/octo/hello/pull/12"}`)
			case strings.HasSuffix(path, "/pulls"):
				_ = json.Unmarshal([]byte(body), &rec.createBody)
				return okReply(`{"number": 12, "html_url": "https://github.com/octo/hello/pull/12"}`)
			case strings.HasPrefix(path, "/repos/octo/hello/git/refs/heads/"):
				rec.deleteCalls++
				rec.deletePath = path
				if rec.deleteStatus != 0 {
					return graphqlReply{code: rec.deleteStatus, body: `{"message": "Reference does not exist"}`}
				}
				return okReply(`{}`)
			case strings.HasSuffix(path, "/merge"):
				rec.mergeCalls++
				_ = json.Unmarshal([]byte(body), &rec.mergeBody)
				if rec.mergeStatus != 0 {
					return graphqlReply{code: rec.mergeStatus, body: rec.mergeBodyFn}
				}
				return okReply(`{"merged": true, "sha": "deadbeef99"}`)
			case strings.HasSuffix(path, "/comments"):
				return okReply(`{"user": {"login": "octocat"}, "body": "LGTM", "created_at": "2026-11-03T10:00:00Z"}`)
			}
			return graphqlReply{code: http.StatusNotFound, body: `{"message":"Not Found"}`}
		})
	return app
}

func TestPullRequestMergeDeletesHeadBranch(t *testing.T) {
	rec := &prWriteRecorder{detailJSON: prDetailResponseSameRepo}
	app := newPullRequestWriteEnv(t, rec)

	code, out := do(t, app, "POST", "/api/pull-requests/octo/hello/12/merge", `{"method":"squash","expectedHead":"abc123def","deleteBranch":true}`)
	if code != http.StatusOK || out["success"] != true {
		t.Fatalf("merge: %d %v", code, out)
	}
	if rec.mergeCalls != 1 || rec.deleteCalls != 1 {
		t.Fatalf("mergeCalls=%d deleteCalls=%d", rec.mergeCalls, rec.deleteCalls)
	}
	if rec.deletePath != "/repos/octo/hello/git/refs/heads/add-retry" {
		t.Fatalf("delete path: %q", rec.deletePath)
	}
	var resp consolev1.MergePullRequestResponse
	decodePRData(t, out, &resp)
	requireFixtureEqual(t, "merge_response.json", marshalPRJSON(t, &resp))
}

func TestPullRequestMergeSkipsForkHeadDelete(t *testing.T) {
	rec := &prWriteRecorder{}
	app := newPullRequestWriteEnv(t, rec)

	code, out := do(t, app, "POST", "/api/pull-requests/octo/hello/12/merge", `{"method":"squash","expectedHead":"abc123def","deleteBranch":true}`)
	if code != http.StatusOK || out["success"] != true {
		t.Fatalf("merge: %d %v", code, out)
	}
	var resp consolev1.MergePullRequestResponse
	decodePRData(t, out, &resp)
	if resp.BranchDeleted {
		t.Fatalf("fork head must not be deleted: %+v", &resp)
	}
	if rec.mergeCalls != 1 || rec.deleteCalls != 0 {
		t.Fatalf("mergeCalls=%d deleteCalls=%d", rec.mergeCalls, rec.deleteCalls)
	}
}

func TestPullRequestMergeDeleteFailureWarns(t *testing.T) {
	rec := &prWriteRecorder{detailJSON: prDetailResponseSameRepo, deleteStatus: http.StatusUnprocessableEntity}
	app := newPullRequestWriteEnv(t, rec)

	code, out := do(t, app, "POST", "/api/pull-requests/octo/hello/12/merge", `{"method":"squash","expectedHead":"abc123def","deleteBranch":true}`)
	if code != http.StatusOK || out["success"] != true {
		t.Fatalf("merged-but-delete-failed must be 200 success: %d %v", code, out)
	}
	warning, _ := out["warning"].(string)
	if !strings.Contains(warning, "Merged, but deleting the head branch failed") {
		t.Fatalf("warning: %q", warning)
	}
	var resp consolev1.MergePullRequestResponse
	decodePRData(t, out, &resp)
	if resp.MergedSha != "deadbeef99" || resp.BranchDeleted {
		t.Fatalf("response: %+v", &resp)
	}
	if rec.deleteCalls != 1 {
		t.Fatalf("deleteCalls=%d", rec.deleteCalls)
	}
}
// Fixture coverage for the session <-> PR link wire types. The fixture is
// shared with Rust and Kotlin so all three decode the same link shape.
func TestPullRequestLinksFixture(t *testing.T) {
	raw := pullRequestsFixture(t, "linked_pull_request.json")

	var linkedPR consolev1.LinkedPullRequest
	if err := (protojson.UnmarshalOptions{DiscardUnknown: true}).Unmarshal([]byte(raw), &linkedPR); err != nil {
		t.Fatal(err)
	}
	if linkedPR.GetRepoOwner() != "octo" || linkedPR.GetRepoName() != "hello" ||
		linkedPR.GetNumber() != 12 || linkedPR.GetSource() != "branch" {
		t.Fatalf("linked PR mapping: %+v", &linkedPR)
	}
	if linkedPR.GetSummary() == nil || linkedPR.GetSummary().GetTitle() != "Add retry" {
		t.Fatalf("linked PR summary: %+v", linkedPR.GetSummary())
	}

	linkedRaw := pullRequestsFixture(t, "linked_session.json")
	var linkedSession consolev1.LinkedSession
	if err := (protojson.UnmarshalOptions{DiscardUnknown: true}).Unmarshal([]byte(linkedRaw), &linkedSession); err != nil {
		t.Fatal(err)
	}
	if linkedSession.GetId() != "s-1" || linkedSession.GetTitle() != "Add retry logic" ||
		linkedSession.GetSettledAt() != 1780000000000 {
		t.Fatalf("linked session mapping: %+v", &linkedSession)
	}
}
