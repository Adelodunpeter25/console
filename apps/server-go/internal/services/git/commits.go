// Commit history via the git CLI: the picker's log, a commit's file list,
// and one commit's patch.
package git

import (
	"fmt"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

const (
	commitLogDefaultLimit = 30
	commitLogMaxLimit     = 100
)

// ListCommits returns HEAD's history, newest first, capped at limit.
// A missing repo and a repo with an unborn HEAD both read as "no commits"
// rather than an error: `git log` fails identically in both, and the picker
// shows the same empty state for a fresh project as for a plain directory.
func (s *GitService) ListCommits(repoPath string, limit int) types.GitCommits {
	if limit <= 0 {
		limit = commitLogDefaultLimit
	}
	limit = min(limit, commitLogMaxLimit)

	out, err := RunGit(repoPath, "--no-pager", "log",
		"--max-count="+strconv.Itoa(limit),
		"--date=iso-strict",
		"--format=%H%x1f%h%x1f%ad%x1f%an%x1f%s")
	if err != nil {
		return types.GitCommits{Commits: []types.GitCommit{}, IsGitRepository: isGitRepo(repoPath)}
	}
	commits := make([]types.GitCommit, 0)
	for _, line := range strings.Split(out, "\n") {
		if strings.TrimSpace(line) == "" {
			continue
		}
		// Only the subject is free text, so it swallows any separator in it.
		f := strings.SplitN(line, "\x1f", 5)
		if len(f) < 5 {
			continue
		}
		commits = append(commits, types.GitCommit{
			SHA: f[0], ShortSHA: f[1], Date: f[2], Author: f[3], Subject: f[4],
		})
	}
	return types.GitCommits{Commits: commits, IsGitRepository: true}
}

// GetCommitDiff returns one commit's patch, or one file's patch from it.
//
// -m --first-parent is not decoration: `git show` prints nothing at all for a
// --no-ff merge, so every merge commit would otherwise open an empty patch.
func (s *GitService) GetCommitDiff(repoPath, sha, filePath string) (string, error) {
	if err := validateSHA(sha); err != nil {
		return "", err
	}
	args := []string{"--no-pager", "show", "--format=", "--no-ext-diff", "-m", "--first-parent", sha}
	if filePath != "" {
		abs, _ := filepath.Abs(filePath)
		args = append(args, "--", abs)
	}
	return RunGit(repoPath, args...)
}

// GetCommitFiles lists the files a commit touched, with numstat counts.
// Two git calls, because --name-status and --numstat do not combine into one
// machine-readable listing (--raw interleaves its own metadata lines).
func (s *GitService) GetCommitFiles(repoPath, sha string) ([]types.GitFileEntry, error) {
	if err := validateSHA(sha); err != nil {
		return nil, err
	}
	nameOut, err := RunGit(repoPath, "--no-pager", "show", "--format=",
		"--name-status", "-z", "-m", "--first-parent", sha)
	if err != nil {
		return nil, err
	}
	numstatOut, err := RunGit(repoPath, "--no-pager", "show", "--format=",
		"--numstat", "-z", "-m", "--first-parent", sha)
	if err != nil {
		return nil, err
	}
	counts := parseNumstatZ(numstatOut)

	files := make([]types.GitFileEntry, 0)
	for _, e := range parseNameStatusZ(nameOut) {
		stats := counts[e.rel]
		files = append(files, types.GitFileEntry{
			Path:      absIn(repoPath, e.rel),
			Status:    e.status,
			Additions: stats[0],
			Deletions: stats[1],
		})
	}
	return files, nil
}

// validateSHA keeps a ref name from becoming a git flag and keeps a
// 40-char hex prefix bounded. Anything else is a client bug, not a lookup.
func validateSHA(sha string) error {
	if len(sha) < 4 || len(sha) > 64 {
		return fmt.Errorf("invalid commit %q", sha)
	}
	for _, c := range sha {
		if (c < '0' || c > '9') && (c < 'a' || c > 'f') && (c < 'A' || c > 'F') {
			return fmt.Errorf("invalid commit %q", sha)
		}
	}
	return nil
}

// absIn makes a repo-relative path absolute, matching the convention
// GET /api/git/status already uses for its file entries.
func absIn(repoPath, rel string) string {
	abs, err := filepath.Abs(filepath.Join(repoPath, rel))
	if err != nil {
		return rel
	}
	return abs
}

type commitFile struct {
	rel    string
	status types.GitFileStatus
}

// splitNUL splits -z output on NUL and drops the trailing empty record.
func splitNUL(out string) []string {
	parts := strings.Split(out, "\x00")
	if n := len(parts); n > 0 && parts[n-1] == "" {
		parts = parts[:n-1]
	}
	return parts
}

// parseNameStatusZ reads `--name-status -z`: a status token then the path, or
// with -z a rename/copy carries the old path and then the new one. The entry
// keeps the *new* path, which is what the viewer and the diff lookup use.
func parseNameStatusZ(out string) []commitFile {
	tokens := splitNUL(out)
	files := make([]commitFile, 0, len(tokens)/2)
	for i := 0; i+1 < len(tokens); i++ {
		status := tokens[i]
		if status == "" {
			continue
		}
		switch status[0] {
		case 'R', 'C':
			if i+2 >= len(tokens) {
				return files
			}
			files = append(files, commitFile{rel: tokens[i+2], status: "R"})
			i += 2
		default:
			files = append(files, commitFile{rel: tokens[i+1], status: normalizeStatus(status[0])})
			i++
		}
	}
	return files
}

// normalizeStatus folds git's letters into the vocabulary GitFileStatus
// already declares ("M", "A", "D", "R", "C", "U", "?", "!").
func normalizeStatus(c byte) types.GitFileStatus {
	switch c {
	case 'A', 'D', 'R', 'C', 'U':
		return types.GitFileStatus(string(c))
	default:
		// M, T (typechange), and anything newer all read as a modification.
		return "M"
	}
}

// parseNumstatZ reads `--numstat -z` into per-file counts. A rename puts an
// empty path after the counts and the old/new paths in the next two records.
func parseNumstatZ(out string) map[string][2]int64 {
	m := make(map[string][2]int64)
	tokens := splitNUL(out)
	for i := 0; i < len(tokens); i++ {
		fields := strings.SplitN(tokens[i], "\t", 3)
		if len(fields) < 2 {
			continue
		}
		var key string
		switch {
		case len(fields) == 3 && fields[2] != "":
			key = fields[2]
		case i+2 < len(tokens):
			key = tokens[i+2]
			i += 2
		default:
			continue
		}
		m[key] = [2]int64{parseNumstatCount(fields[0]), parseNumstatCount(fields[1])}
	}
	return m
}

// parseNumstatCount reads one count; binary files report "-" and count as 0.
func parseNumstatCount(s string) int64 {
	n, err := strconv.ParseInt(strings.TrimSpace(s), 10, 64)
	if err != nil {
		return 0
	}
	return n
}
