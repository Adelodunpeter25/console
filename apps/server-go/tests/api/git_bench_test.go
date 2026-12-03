package tests

import (
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"testing"

	"google.golang.org/protobuf/encoding/protojson"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
)

// bigRepo builds a repo whose HEAD rewrites a 20k-line file, so patch handling
// and wire encoding are measured at a realistic worst case.
func bigRepo(b *testing.B) string {
	b.Helper()
	dir := b.TempDir()
	run := func(args ...string) {
		b.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		cmd.Env = append(os.Environ(),
			"GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@t",
			"GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@t")
		if out, err := cmd.CombinedOutput(); err != nil {
			b.Fatalf("git %v: %s", args, out)
		}
	}
	run("init", "-q", "-b", "main")
	var old, neu strings.Builder
	for i := 0; i < 20000; i++ {
		old.WriteString("line of generated content number " + strconv.Itoa(i) + "\n")
		if i%2 == 0 {
			neu.WriteString("line of generated content number " + strconv.Itoa(i) + " changed\n")
		}
	}
	if err := os.WriteFile(filepath.Join(dir, "big.txt"), []byte(old.String()), 0o644); err != nil {
		b.Fatal(err)
	}
	run("add", ".")
	run("commit", "-q", "-m", "base")
	if err := os.WriteFile(filepath.Join(dir, "big.txt"), []byte(neu.String()), 0o644); err != nil {
		b.Fatal(err)
	}
	run("commit", "-q", "-a", "-m", "big rewrite")
	return dir
}

func BenchmarkGitListCommits(b *testing.B) {
	repo := bigRepo(b)
	svc := gitsvc.NewGitService()
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		svc.ListCommits(repo, 30, "", "")
	}
}

func BenchmarkGitCommitFiles(b *testing.B) {
	repo := bigRepo(b)
	svc := gitsvc.NewGitService()
	head := svc.ListCommits(repo, 1, "", "").Commits[0].SHA
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		if _, err := svc.GetCommitFiles(repo, head); err != nil {
			b.Fatal(err)
		}
	}
}

func BenchmarkGitCommitDiff(b *testing.B) {
	repo := bigRepo(b)
	svc := gitsvc.NewGitService()
	head := svc.ListCommits(repo, 1, "", "").Commits[0].SHA
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		if out, err := svc.GetCommitDiff(repo, head, ""); err != nil || out == "" {
			b.Fatal(err)
		}
	}
}

// BenchmarkGitDiffProtoJSON isolates the server's only per-byte CPU cost on
// the diff path: protojson escaping, which scales wire size and time.
func BenchmarkGitDiffProtoJSON(b *testing.B) {
	repo := bigRepo(b)
	svc := gitsvc.NewGitService()
	head := svc.ListCommits(repo, 1, "", "").Commits[0].SHA
	diff, err := svc.GetCommitDiff(repo, head, "")
	if err != nil {
		b.Fatal(err)
	}
	msg := &consolev1.GitDiffResponse{Path: "/big.txt", Diff: diff}
	b.Logf("raw diff %d bytes", len(diff))
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		raw, err := protojson.Marshal(msg)
		if err != nil {
			b.Fatal(err)
		}
		if i == 0 {
			b.Logf("encoded %d bytes (%.2fx)", len(raw), float64(len(raw))/float64(len(diff)))
		}
	}
}
