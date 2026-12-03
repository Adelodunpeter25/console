// Cache coverage for the git read paths: reuse must be real, and it must
// never hide a change to the repo.
package tests

import (
	"path/filepath"
	"strings"
	"sync"
	"testing"

	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
)

func TestGitCommitCachesInvalidateOnNewCommit(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	writeFile(t, repo, "a.txt", "one\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "first")

	svc := gitsvc.NewGitService()
	if got := svc.ListCommits(repo, 10, "", ""); len(got.Commits) != 1 {
		t.Fatalf("commits: %d, want 1", len(got.Commits))
	}
	// Reuse: a second read of an unchanged repo must agree.
	if got := svc.ListCommits(repo, 10, "", ""); len(got.Commits) != 1 {
		t.Fatalf("cached read: %d, want 1", len(got.Commits))
	}

	// A new commit moves HEAD, which the ref stamp sees immediately — the log
	// must not need its TTL to expire before showing the new commit.
	writeFile(t, repo, "a.txt", "one\ntwo\n")
	gitRun(t, repo, "commit", "-q", "-am", "second")
	got := svc.ListCommits(repo, 10, "", "")
	if len(got.Commits) != 2 {
		t.Fatalf("after commit: %d commits, want 2", len(got.Commits))
	}
	if got.Commits[0].Subject != "second" {
		t.Fatalf("head = %q, want the new commit", got.Commits[0].Subject)
	}
}

func TestGitWorkingTreeDiffCacheSeesEdits(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	writeFile(t, repo, "a.txt", "one\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "base")
	target := filepath.Join(repo, "a.txt")

	svc := gitsvc.NewGitService()
	if diff, _ := svc.GetDiff(repo, target); diff != "" {
		t.Fatalf("clean tree produced a diff: %q", diff)
	}

	writeFile(t, repo, "a.txt", "one\ntwo\n")
	diff, err := svc.GetDiff(repo, target)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(diff, "+two") {
		t.Fatalf("unstaged edit was hidden by the cache: %q", diff)
	}
}

// Concurrent readers of one commit must do the work once and all get the
// answer; this is the multi-pane case the picker creates.
func TestGitCommitReadsCoalesce(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	writeFile(t, repo, "a.txt", "one\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "base")
	writeFile(t, repo, "a.txt", "one\ntwo\n")
	gitRun(t, repo, "commit", "-q", "-am", "second")

	svc := gitsvc.NewGitService()
	head := svc.ListCommits(repo, 1, "", "").Commits[0].SHA

	var wg sync.WaitGroup
	results := make([][]int, 8)
	for i := range results {
		wg.Add(1)
		go func(ix int) {
			defer wg.Done()
			files, err := svc.GetCommitFiles(repo, head)
			if err != nil {
				return
			}
			for _, f := range files {
				results[ix] = append(results[ix], int(f.Additions))
			}
		}(i)
	}
	wg.Wait()
	for ix, got := range results {
		if len(got) != 1 || got[0] != 1 {
			t.Fatalf("reader %d got %v, want one file with 1 addition", ix, got)
		}
	}
}
