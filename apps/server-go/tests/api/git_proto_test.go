// Git migration coverage: proto-built payloads must match the shared golden
// fixtures, and the status/diff/branches/checkout routes keep their semantics.
package tests

import (
	"io"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
	"github.com/MoeForge/moego/json"

	"github.com/gofiber/fiber/v3"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"
	"time"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/routes"
	fssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func gitFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "git", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func TestGitProtoMatchesFixtures(t *testing.T) {
	zero := uint32(0)
	two := uint32(2)
	twelve := uint32(12)
	four := uint32(4)
	check := func(name string, msg proto.Message) {
		t.Helper()
		raw, err := protojson.Marshal(msg)
		if err != nil {
			t.Fatal(err)
		}
		if compactJSON(t, raw) != gitFixture(t, name) {
			t.Fatalf("%s drifted:\n got %s\nwant %s", name, compactJSON(t, raw), gitFixture(t, name))
		}
	}

	check("status.json", &consolev1.GitStatusSummary{
		Branch:          "main",
		IsGitRepository: true,
		TotalFiles:      &two, TotalAdditions: &twelve, TotalDeletions: &four,
		Files: []*consolev1.GitFileEntry{
			{Path: "/r/a.go", Status: "M", Staged: true, Additions: &twelve, Deletions: &four, IconKey: strptr("go")},
			{Path: "/r/b.go", Status: "?", Additions: &zero, Deletions: &zero, IconKey: strptr("go")},
		},
	})
	check("branches.json", &consolev1.GitBranchesResponse{
		Branches: []*consolev1.GitBranchInfo{
			{Name: "main", Current: true},
			{Name: "dev"},
		},
		IsGitRepository: true,
	})
	check("diff.json", &consolev1.GitDiffResponse{
		Path: "/r/a.go",
		ParsedDiff: &consolev1.ParsedDiff{Added: 1, Removed: 1, Lines: []*consolev1.DiffLine{
			{Kind: consolev1.DiffLineKind_DIFF_LINE_KIND_CONTEXT, Text: "package main", OldNo: 1, NewNo: 1},
			{Kind: consolev1.DiffLineKind_DIFF_LINE_KIND_REMOVED, Text: "old line", OldNo: 2},
			{Kind: consolev1.DiffLineKind_DIFF_LINE_KIND_ADDED, Text: "new line", NewNo: 2},
			{Kind: consolev1.DiffLineKind_DIFF_LINE_KIND_CONTEXT, Text: "context", OldNo: 3, NewNo: 3},
		}},
	})
	check("checkout.json", &consolev1.GitCheckoutResponse{Branch: "dev"})
	check("log.json", &consolev1.GitCommitsResponse{
		Commits: []*consolev1.GitCommit{
			{
				Sha: "1111111111111111111111111111111111111111", ShortSha: "1111111",
				Subject: "Add the picker", Author: "Ada Lovelace", Date: "2026-01-02T03:04:05Z",
			},
			{
				Sha: "2222222222222222222222222222222222222222", ShortSha: "2222222",
				Subject: "Initial commit", Author: "Grace Hopper", Date: "2026-01-01T00:00:00Z",
			},
		},
		IsGitRepository: true,
	})
	check("log_empty.json", &consolev1.GitCommitsResponse{IsGitRepository: true})
	check("commit_files.json", &consolev1.GitCommitFilesResponse{
		Files: []*consolev1.GitFileEntry{
			{Path: "/r/a.go", Status: "M", Additions: &two, Deletions: &zero, IconKey: strptr("go")},
			{Path: "/r/b.go", Status: "R", Additions: &zero, Deletions: &zero, IconKey: strptr("go")},
		},
	})
	check("diff_with_commit.json", &consolev1.GitDiffResponse{
		Path: "/r/a.go", CommitSha: proto.String("1111111"),
	})

	// Fixtures stay parseable with unknown-field tolerance.
	var decoded consolev1.GitStatusSummary
	unmarshal := protojson.UnmarshalOptions{DiscardUnknown: true}
	if err := unmarshal.Unmarshal([]byte(gitFixture(t, "status.json")), &decoded); err != nil {
		t.Fatal(err)
	}
	if decoded.GetBranch() != "main" || len(decoded.GetFiles()) != 2 || !decoded.GetIsGitRepository() {
		t.Fatalf("decoded: %+v", &decoded)
	}
}

func TestGitBranchesIncludeRemotes(t *testing.T) {
	repo := gitRepo(t)
	// Fake a remote-tracking branch and origin/HEAD without a real remote.
	for _, args := range [][]string{
		{"update-ref", "refs/remotes/origin/develop", "HEAD"},
		{"update-ref", "refs/remotes/origin/main", "HEAD"},
		{"symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"},
	} {
		cmd := exec.Command("git", args...)
		cmd.Dir = repo
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %s", args, out)
		}
	}

	branches := gitsvc.NewGitService().ListBranches(repo)
	if !branches.IsGitRepository {
		t.Fatal("expected a git repository")
	}
	byName := map[string]types.GitBranchInfo{}
	for _, b := range branches.Branches {
		byName[b.Name] = b
	}
	if dev := byName["origin/develop"]; !dev.Remote || dev.Current {
		t.Fatalf("origin/develop: %+v", dev)
	}
	if head := byName["origin/HEAD"]; head.Name != "" {
		t.Fatalf("origin/HEAD must be skipped, got %+v", head)
	}
	if local := byName["main"]; local.Remote || !local.Current {
		t.Fatalf("local main: %+v", local)
	}
}

func TestGitRoutesStatusAndCheckout(t *testing.T) {
	repo := gitRepo(t)
	if err := os.WriteFile(filepath.Join(repo, "tracked.txt"), []byte("one\ntwo\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	watch, err := fssvc.NewFsWatchService()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(watch.Close)
	app := fiber.New()
	routes.RegisterGitRoutes(app, gitsvc.NewGitService(), watch)

	get := func(target string) (int, map[string]any) {
		req := httptest.NewRequest("GET", target+"?path="+repo, nil)
		resp, err := app.Test(req, fiber.TestConfig{Timeout: 10000 * time.Millisecond})
		if err != nil {
			t.Fatal(err)
		}
		raw, _ := io.ReadAll(resp.Body)
		var envelope struct {
			Success bool            `json:"success"`
			Data    json.RawMessage `json:"data"`
		}
		if err := json.Unmarshal(raw, &envelope); err != nil || !envelope.Success {
			t.Fatalf("envelope: %s", raw)
		}
		var data map[string]any
		if err := json.Unmarshal(envelope.Data, &data); err != nil {
			t.Fatalf("data: %s", envelope.Data)
		}
		return resp.StatusCode, data
	}

	// Untracked file shows with string status and numeric counts.
	if _, data := get("/api/git/status"); data["branch"] != "main" {
		t.Fatalf("branch: %v", data)
	} else {
		files, _ := data["files"].([]any)
		if len(files) != 1 {
			t.Fatalf("files: %v", data)
		}
		entry := files[0].(map[string]any)
		if _, isString := entry["status"].(string); !isString {
			t.Fatalf("status must stay a string: %v", entry)
		}
		if _, isNumber := entry["additions"].(float64); !isNumber {
			t.Fatalf("additions must stay a number: %v", entry)
		}
	}

	// Branches list the current branch; checkout moves it.
	if _, data := get("/api/git/branches"); data["isGitRepository"] != true {
		t.Fatalf("branches: %v", data)
	}
	// The target branch must exist: checkout does not create it.
	branchCmd := exec.Command("git", "branch", "feature")
	branchCmd.Dir = repo
	if out, err := branchCmd.CombinedOutput(); err != nil {
		t.Fatalf("git branch: %s", out)
	}
	checkout := httptest.NewRequest("POST", "/api/git/checkout",
		strings.NewReader(`{"path":"`+repo+`","branch":"feature"}`))
	checkout.Header.Set("Content-Type", "application/json")
	resp, err := app.Test(checkout, fiber.TestConfig{Timeout: 10000 * time.Millisecond})
	if err != nil {
		t.Fatal(err)
	}
	raw, _ := io.ReadAll(resp.Body)
	var checkoutEnv struct {
		Success bool            `json:"success"`
		Data    json.RawMessage `json:"data"`
	}
	if err := json.Unmarshal(raw, &checkoutEnv); err != nil || !checkoutEnv.Success {
		t.Fatalf("checkout envelope: %s", raw)
	}
	var out map[string]any
	if err := json.Unmarshal(checkoutEnv.Data, &out); err != nil || out["branch"] != "feature" {
		t.Fatalf("checkout data: %s", checkoutEnv.Data)
	}

	// Validation preserved.
	bad := httptest.NewRequest("GET", "/api/git/status", nil)
	if resp, err := app.Test(bad, fiber.TestConfig{Timeout: 10000 * time.Millisecond}); err != nil || resp.StatusCode != 400 {
		t.Fatalf("missing path must 400: %v", resp)
	}
}

// gitRepo makes a repository with one committed file, for the route tests that
// need a real checkout to produce a status or diff.
func gitRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	run := func(args ...string) {
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		cmd.Env = append(os.Environ(), "GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@t", "GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@t")
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %s", args, out)
		}
	}
	run("init", "-b", "main")
	run("config", "user.email", "t@t")
	run("config", "user.name", "t")
	if err := os.WriteFile(filepath.Join(dir, "tracked.txt"), []byte("one\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	run("add", ".")
	run("commit", "-m", "init")
	return dir
}
