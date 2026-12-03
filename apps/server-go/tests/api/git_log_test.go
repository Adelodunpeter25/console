// Commit picker coverage: git log, a commit's file list, and one commit's
// patch, plus the working-tree per-file diff the picker relies on.
package tests

import (
	"io"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v2"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/routes"
	fssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
)

// commitPickerApp is the git route group with a real fs watch service, as
// registered in routes.New.
func commitPickerApp(t *testing.T) *fiber.App {
	t.Helper()
	watch, err := fssvc.NewFsWatchService()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(watch.Close)
	app := fiber.New()
	routes.RegisterGitRoutes(app, gitsvc.NewGitService(), watch)
	return app
}

// commitGet unwraps one git route's proto envelope into a plain map.
func commitGet(t *testing.T, app *fiber.App, target string) (int, map[string]any) {
	t.Helper()
	resp, err := app.Test(httptest.NewRequest("GET", target, nil), 10000)
	if err != nil {
		t.Fatal(err)
	}
	raw, _ := io.ReadAll(resp.Body)
	var envelope struct {
		Success bool            `json:"success"`
		Data    json.RawMessage `json:"data"`
	}
	if err := json.Unmarshal(raw, &envelope); err != nil {
		t.Fatalf("envelope: %s", raw)
	}
	if !envelope.Success {
		return resp.StatusCode, nil
	}
	var data map[string]any
	if err := json.Unmarshal(envelope.Data, &data); err != nil {
		t.Fatalf("data: %s", envelope.Data)
	}
	return resp.StatusCode, data
}

// gitRun runs one git command in dir; -q keeps the test output readable.
func gitRun(t *testing.T, dir string, args ...string) string {
	t.Helper()
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(),
		"GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@t",
		"GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@t")
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("git %v: %s", args, out)
	}
	return string(out)
}

func writeFile(t *testing.T, dir, name, content string) {
	t.Helper()
	path := filepath.Join(dir, name)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestGitListCommitsOrderAndFields(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	writeFile(t, repo, "a.txt", "one\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "Initial commit")
	writeFile(t, repo, "a.txt", "one\ntwo\n")
	gitRun(t, repo, "commit", "-q", "-am", "Grow the file")
	writeFile(t, repo, "b.txt", "new\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "Add b")

	svc := gitsvc.NewGitService()
	got := svc.ListCommits(repo, 10, "", "")
	if !got.IsGitRepository {
		t.Fatal("expected a git repository")
	}
	if len(got.Commits) != 3 {
		t.Fatalf("commits: %d, want 3", len(got.Commits))
	}
	// Newest first.
	want := []string{"Add b", "Grow the file", "Initial commit"}
	for i, subject := range want {
		if got.Commits[i].Subject != subject {
			t.Fatalf("commit %d subject = %q, want %q", i, got.Commits[i].Subject, subject)
		}
	}
	head := got.Commits[0]
	if len(head.SHA) != 40 || !strings.HasPrefix(head.SHA, head.ShortSHA) {
		t.Fatalf("sha %q / short %q", head.SHA, head.ShortSHA)
	}
	if head.Author != "t" {
		t.Fatalf("author = %q", head.Author)
	}
	if head.Date == "" || !strings.Contains(head.Date, "T") {
		t.Fatalf("date = %q, want ISO 8601", head.Date)
	}

	// limit clamps instead of erroring.
	if limited := svc.ListCommits(repo, 1, "", ""); len(limited.Commits) != 1 {
		t.Fatalf("limit 1 returned %d commits", len(limited.Commits))
	}
}

func TestGitListCommitsWithoutRepoOrCommits(t *testing.T) {
	svc := gitsvc.NewGitService()

	// Not a repo at all: empty, not an error.
	plain := t.TempDir()
	if got := svc.ListCommits(plain, 5, "", ""); got.IsGitRepository || len(got.Commits) != 0 {
		t.Fatalf("plain dir: %+v", got)
	}

	// A repo whose HEAD is unborn fails git log the same way, and the picker
	// shows the same empty state rather than an error banner.
	unborn := t.TempDir()
	gitRun(t, unborn, "init", "-q", "-b", "main")
	got := svc.ListCommits(unborn, 5, "", "")
	if len(got.Commits) != 0 {
		t.Fatalf("unborn HEAD: %+v", got)
	}
	if !got.IsGitRepository {
		t.Fatal("an unborn repo is still a repository")
	}
}

func TestGitCommitDiffIsScoped(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	writeFile(t, repo, "a.txt", "one\n")
	writeFile(t, repo, "b.txt", "bee\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "first")
	writeFile(t, repo, "a.txt", "one\ntwo\n")
	gitRun(t, repo, "commit", "-q", "-am", "touch a")

	svc := gitsvc.NewGitService()
	head := svc.ListCommits(repo, 1, "", "").Commits[0]

	whole, err := svc.GetCommitDiff(repo, head.SHA, "")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(whole, "a.txt") || strings.Contains(whole, "b.txt") {
		t.Fatalf("whole-commit diff: %q", whole)
	}

	// One file only, addressed by absolute path like the status route returns.
	one, err := svc.GetCommitDiff(repo, head.SHA, filepath.Join(repo, "a.txt"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(one, "+two") || strings.Contains(one, "b.txt") {
		t.Fatalf("per-file diff: %q", one)
	}
	// The earlier commit's patch must not leak in.
	if strings.Contains(one, "diff --git a/b.txt") {
		t.Fatalf("other commit leaked: %q", one)
	}
}

func TestGitCommitDiffRejectsBadSHA(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	writeFile(t, repo, "a.txt", "one\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "first")

	svc := gitsvc.NewGitService()
	for _, sha := range []string{"", "ab", "zzzz", "--output=/tmp/x", "HEAD", "abc def"} {
		if _, err := svc.GetCommitDiff(repo, sha, ""); err == nil {
			t.Fatalf("%q must be rejected", sha)
		}
		if _, err := svc.GetCommitFiles(repo, sha); err == nil {
			t.Fatalf("%q must be rejected by commit-files", sha)
		}
	}
}

func TestGitCommitFilesMergeAndRename(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	writeFile(t, repo, "kept.txt", "k\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "base")

	// A rename: the entry keeps the new path.
	gitRun(t, repo, "mv", "kept.txt", "moved.txt")
	gitRun(t, repo, "commit", "-q", "-m", "rename")
	svc := gitsvc.NewGitService()
	renameHead := svc.ListCommits(repo, 1, "", "").Commits[0]
	renameFiles, err := svc.GetCommitFiles(repo, renameHead.SHA)
	if err != nil {
		t.Fatal(err)
	}
	if len(renameFiles) != 1 || renameFiles[0].Status != "R" {
		t.Fatalf("rename files: %+v", renameFiles)
	}
	if filepath.Base(renameFiles[0].Path) != "moved.txt" {
		t.Fatalf("rename path = %q, want the new name", renameFiles[0].Path)
	}

	// A --no-ff merge prints nothing without -m --first-parent, so it would
	// otherwise show an empty list and an empty patch.
	gitRun(t, repo, "checkout", "-q", "-b", "feat")
	writeFile(t, repo, "feature.txt", "f\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "feature work")
	gitRun(t, repo, "checkout", "-q", "main")
	gitRun(t, repo, "merge", "-q", "--no-ff", "-m", "merge feature", "feat")

	mergeHead := svc.ListCommits(repo, 1, "", "").Commits[0]
	if mergeHead.Subject != "merge feature" {
		t.Fatalf("head = %q", mergeHead.Subject)
	}
	mergeFiles, err := svc.GetCommitFiles(repo, mergeHead.SHA)
	if err != nil {
		t.Fatal(err)
	}
	if len(mergeFiles) == 0 {
		t.Fatal("merge commit listed no files")
	}
	if filepath.Base(mergeFiles[0].Path) != "feature.txt" {
		t.Fatalf("merge files: %+v", mergeFiles)
	}
	mergeDiff, err := svc.GetCommitDiff(repo, mergeHead.SHA, "")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(mergeDiff, "feature.txt") {
		t.Fatalf("merge diff is empty: %q", mergeDiff)
	}
}

func TestGitCommitFilesCountsAndBinary(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	writeFile(t, repo, "a.txt", "one\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "base")

	writeFile(t, repo, "a.txt", "one\ntwo\nthree\n")
	writeFile(t, repo, "bin.dat", "\x00\x01\x02\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "grow and add binary")

	svc := gitsvc.NewGitService()
	head := svc.ListCommits(repo, 1, "", "").Commits[0]
	files, err := svc.GetCommitFiles(repo, head.SHA)
	if err != nil {
		t.Fatal(err)
	}
	byName := map[string]struct {
		status               string
		additions, deletions int64
	}{}
	for _, f := range files {
		byName[filepath.Base(f.Path)] = struct {
			status               string
			additions, deletions int64
		}{string(f.Status), f.Additions, f.Deletions}
	}
	if got := byName["a.txt"]; got.status != "M" || got.additions != 2 || got.deletions != 0 {
		t.Fatalf("a.txt: %+v", got)
	}
	// Binary files report "-"/"-", which counts as zero rather than failing.
	if got, ok := byName["bin.dat"]; !ok || got.status != "A" || got.additions != 0 {
		t.Fatalf("bin.dat: %+v", got)
	}
}

// The working-tree per-file diff used to return the whole tree: the pathspec
// was folded into the revision as one argv element, git rejected it, and the
// caller fell through to a bare `git diff`.
func TestGitWorkingTreeDiffIsPerFile(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	writeFile(t, repo, "a.txt", "one\n")
	writeFile(t, repo, "b.txt", "bee\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "base")

	writeFile(t, repo, "a.txt", "one\ntwo\n")
	writeFile(t, repo, "b.txt", "bee\nmore\n")
	// b.txt is staged only: a bare `git diff` would never show it.
	gitRun(t, repo, "add", "b.txt")

	svc := gitsvc.NewGitService()
	diff, err := svc.GetDiff(repo, filepath.Join(repo, "a.txt"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(diff, "a/a.txt") || strings.Contains(diff, "b/b.txt") {
		t.Fatalf("per-file diff leaked other files: %q", diff)
	}

	staged, err := svc.GetDiff(repo, filepath.Join(repo, "b.txt"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(staged, "b/b.txt") {
		t.Fatalf("staged-only file rendered no diff: %q", staged)
	}
}

func TestGitRoutesLogAndCommitFiles(t *testing.T) {
	repo := gitRepo(t)
	writeFile(t, repo, "tracked.txt", "one\ntwo\n")
	gitRun(t, repo, "commit", "-q", "-am", "second")

	app := commitPickerApp(t)

	get := func(target string) map[string]any {
		t.Helper()
		code, data := commitGet(t, app, target+"?path="+repo)
		if code != 200 {
			t.Fatalf("%s: status %d", target, code)
		}
		return data
	}

	logData := get("/api/git/log")
	commits, _ := logData["commits"].([]any)
	if len(commits) < 2 {
		t.Fatalf("log: %v", logData)
	}
	head := commits[0].(map[string]any)
	for _, key := range []string{"sha", "shortSha", "subject", "author", "date"} {
		if _, ok := head[key].(string); !ok {
			t.Fatalf("log head missing %q: %v", key, head)
		}
	}
	if head["subject"] != "second" {
		t.Fatalf("log head: %v", head)
	}
	if logData["isGitRepository"] != true {
		t.Fatalf("isGitRepository: %v", logData)
	}

	sha := head["sha"].(string)
	code, filesData := commitGet(t, app, "/api/git/commit-files?path="+repo+"&commit="+sha)
	if code != 200 {
		t.Fatalf("commit-files status = %d", code)
	}
	files, _ := filesData["files"].([]any)
	if len(files) != 1 {
		t.Fatalf("commit files: %v", filesData)
	}
	entry := files[0].(map[string]any)
	if entry["status"] != "M" {
		t.Fatalf("status: %v", entry)
	}
	if _, isNumber := entry["additions"].(float64); !isNumber {
		t.Fatalf("additions must stay a number: %v", entry)
	}

	// Per-file patch from that commit echoes the sha back.
	_, diffData := commitGet(t, app, "/api/git/diff?repoPath="+repo+
		"&path="+filepath.Join(repo, "tracked.txt")+"&commit="+sha)
	if diffData["commitSha"] != sha {
		t.Fatalf("commitSha: %v", diffData)
	}
	if diff, _ := diffData["diff"].(string); !strings.Contains(diff, "+two") {
		t.Fatalf("commit diff: %v", diffData)
	}

	// A bad sha is a client error, not a 500.
	if code, _ := commitGet(t, app, "/api/git/commit-files?path="+repo+"&commit=not-a-sha"); code != 400 {
		t.Fatalf("bad commit status = %d, want 400", code)
	}
	if code, _ := commitGet(t, app, "/api/git/log"); code != 400 {
		t.Fatalf("missing path status = %d, want 400", code)
	}
}
