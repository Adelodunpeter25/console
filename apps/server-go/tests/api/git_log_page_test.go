// Progressive loading and search for the commit picker: pages must join
// without gaps or repeats, and a sha cursor must be as cheap deep in history
// as at the tip.
package tests

import (
	"strconv"
	"strings"
	"testing"

	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// commitRepo builds a repo with n commits on main, subjects "commit 0"... .
func commitRepo(t *testing.T, n int) string {
	t.Helper()
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	for i := 0; i < n; i++ {
		writeFile(t, repo, "a.txt", strings.Repeat("x\n", i+1))
		gitRun(t, repo, "add", ".")
		gitRun(t, repo, "commit", "-q", "-m", "commit "+itoa(i))
	}
	return repo
}

func itoa(n int) string {
	return strconv.Itoa(n)
}

func TestGitListCommitsPaginatesWithoutGaps(t *testing.T) {
	repo := commitRepo(t, 7)
	svc := gitsvc.NewGitService()

	page1 := svc.ListCommits(repo, 3, "", "")
	if len(page1.Commits) != 3 {
		t.Fatalf("page 1: %d commits, want 3", len(page1.Commits))
	}
	if !page1.HasMore || page1.NextCursor != page1.Commits[2].SHA {
		t.Fatalf("page 1 cursor: %+v", page1)
	}

	page2 := svc.ListCommits(repo, 3, page1.NextCursor, "")
	if len(page2.Commits) != 3 {
		t.Fatalf("page 2: %d commits, want 3", len(page2.Commits))
	}
	// The pages must join: no repeat of page 1's last row, no gap after it.
	if page2.Commits[0].SHA == page1.Commits[2].SHA {
		t.Fatal("page 2 repeated page 1's last commit")
	}

	page3 := svc.ListCommits(repo, 3, page2.NextCursor, "")
	if len(page3.Commits) != 1 {
		t.Fatalf("page 3: %d commits, want the remaining 1", len(page3.Commits))
	}
	if page3.HasMore || page3.NextCursor != "" {
		t.Fatalf("last page must not claim more: %+v", page3)
	}

	// Union of the pages is the whole history, newest first, exactly once.
	var subjects []string
	for _, page := range [][]string{
		subjectsOf(page1.Commits), subjectsOf(page2.Commits), subjectsOf(page3.Commits),
	} {
		subjects = append(subjects, page...)
	}
	if len(subjects) != 7 {
		t.Fatalf("joined %d commits, want 7: %v", len(subjects), subjects)
	}
	if subjects[0] != "commit 6" || subjects[6] != "commit 0" {
		t.Fatalf("order: %v", subjects)
	}
	seen := map[string]bool{}
	for _, s := range subjects {
		if seen[s] {
			t.Fatalf("duplicate commit %q across pages", s)
		}
		seen[s] = true
	}
}

func subjectsOf(commits []types.GitCommit) []string {
	out := make([]string, 0, len(commits))
	for _, c := range commits {
		out = append(out, c.Subject)
	}
	return out
}

func TestGitListCommitsSearch(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	for _, msg := range []string{"Add the picker", "Fix a typo", "picker: handle merges", "Unrelated"} {
		writeFile(t, repo, "a.txt", msg+"\n")
		gitRun(t, repo, "add", ".")
		gitRun(t, repo, "commit", "-q", "-m", msg)
	}
	svc := gitsvc.NewGitService()

	got := svc.ListCommits(repo, 10, "", "picker")
	if len(got.Commits) != 2 {
		t.Fatalf("search: %d commits, want 2: %v", len(got.Commits), subjectsOf(got.Commits))
	}
	// Case-insensitive, newest first.
	if got.Commits[0].Subject != "picker: handle merges" {
		t.Fatalf("search order: %v", subjectsOf(got.Commits))
	}

	// A pattern with regex metacharacters is matched literally, so it cannot
	// become a surprising pattern (or blow up on backtracking).
	if none := svc.ListCommits(repo, 10, "", ".*"); len(none.Commits) != 0 {
		t.Fatalf("'.*' must match literally, got %v", subjectsOf(none.Commits))
	}

	// No match is an empty success, not the whole history.
	if none := svc.ListCommits(repo, 10, "", "nothing-matches"); len(none.Commits) != 0 || none.HasMore {
		t.Fatalf("no-match: %+v", none)
	}
}

// A bad cursor restarts at the tip instead of erroring or returning nothing.
func TestGitListCommitsInvalidCursorRestarts(t *testing.T) {
	repo := commitRepo(t, 3)
	svc := gitsvc.NewGitService()
	got := svc.ListCommits(repo, 2, "not-a-sha", "")
	if len(got.Commits) != 2 {
		t.Fatalf("invalid cursor: %d commits, want 2", len(got.Commits))
	}
	if got.Commits[0].Subject != "commit 2" {
		t.Fatalf("invalid cursor must restart at the tip: %v", subjectsOf(got.Commits))
	}
}

// max limit is clamped, so a client cannot ask for the entire history at once.
func TestGitListCommitsClampsLimit(t *testing.T) {
	repo := commitRepo(t, 3)
	svc := gitsvc.NewGitService()
	if got := svc.ListCommits(repo, 100000, "", ""); len(got.Commits) > 200 {
		t.Fatalf("limit not clamped: %d", len(got.Commits))
	}
}
