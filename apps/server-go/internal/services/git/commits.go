// Commit history via the git CLI: the picker's log, a commit's file list,
// and one commit's patch.
//
// Every git process here costs ~2.5ms of pure fork/exec before it does any
// work, and the Changes surface asks for this data repeatedly, so reads are
// cached (see cache.go) and a commit's file list is fetched in one process
// instead of two.
package git

import (
	"fmt"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

const (
	commitLogDefaultLimit = 50
	commitLogMaxLimit     = 200
	// commitSearchMaxQuery bounds the query a client can send.
	commitSearchMaxQuery = 200
	// commitSearchMaxScan bounds how many commits one search reads. Matching
	// cannot stop the walk early the way an unfiltered page can, so this keeps
	// a search over a very large repository from walking all of it.
	commitSearchMaxScan = 20000
)

// ListCommits returns one page of HEAD's history, newest first.
//
// Paging is by sha cursor rather than offset: resuming from 'before' costs the
// same wherever you are in history, where an offset re-walks and discards
// everything above it (measured 8.6ms for page 1 against 23.6ms for page 101
// on a 4k-commit repo).
//
// query is matched against the subject, the author and the full sha, as one
// case-insensitive substring. It is deliberately NOT pushed into git:
//
//   - git cannot express it. --grep matches the message and --author the
//     author, and they combine with AND; git refuses --or alongside --author
//     outright, so "subject or author" is not a single git invocation.
//   - Matching in git costs two processes and is slower, not faster. Measured
//     on 4,208 commits, a query matching nothing (the worst case, since nothing
//     can end the walk early): --grep 26ms, --author 27ms, one full walk whose
//     output is filtered here 31ms. The 5ms buys one process, one rule, and the
//     sha and author matches git cannot do at all.
//   - git's own matching is not what the picker shows. --grep searches the
//     whole message body, including trailers the list never displays, so a row
//     could appear with nothing on it matching the query.
//
// Filtering on the tidy format the parser already needs also keeps the cursor
// semantics honest: the walk is identical whether a query is set or not.
//
// A missing repo and a repo with an unborn HEAD both read as "no commits"
// rather than an error: git log fails identically in both, and the picker
// shows the same empty state for a fresh project as for a plain directory.
func (s *GitService) ListCommits(repoPath string, limit int, before, query string) types.GitCommits {
	if limit <= 0 {
		limit = commitLogDefaultLimit
	}
	limit = min(limit, commitLogMaxLimit)
	before = strings.TrimSpace(before)
	if before != "" && validateSHA(before) != nil {
		// An unusable cursor restarts from the tip rather than failing: the
		// list is still correct, it just pads from the top.
		before = ""
	}
	query = strings.TrimSpace(query)
	if len(query) > commitSearchMaxQuery {
		query = query[:commitSearchMaxQuery]
	}

	key := strings.Join([]string{repoPath, strconv.Itoa(limit), before, query}, "\x00")
	// A text search result depends on the repo's content, so it is stamped like
	// the structural read. Tips are fixed, so both stay correct.
	out, _ := s.commits.getOrFill(key, refStamp(repoPath), commitLogTTL, func() (types.GitCommits, error) {
		return readCommits(repoPath, limit, before, query), nil
	})
	return out
}

// readCommits walks one page of history and filters it.
//
// Without a query it stops as soon as it has a page plus its probe row, so the
// common case costs one short walk. With a query the walk cannot stop early —
// a match may be anywhere — so it reads the whole history and returns the first
// page of matches, bounded by commitSearchMaxScan to keep a hostile query off
// an enormous repository. Measured on 4,208 commits: 3ms unfiltered, 31ms per
// full walk when searching.
func readCommits(repoPath string, limit int, before, query string) types.GitCommits {
	needle := strings.ToLower(query)
	maxCount := limit + 1
	if needle != "" {
		// One extra row tells us whether another page exists without a second
		// call (or a rev-list --count, which is a full walk). A search reads
		// the whole history and filters, so it must not stop at one page.
		maxCount = 0
	}
	args := []string{"--no-pager", "log",
		"--date=iso-strict",
		"--format=%H%x1f%ad%x1f%an%x1f%s"}
	if maxCount > 0 {
		args = append(args, "--max-count="+strconv.Itoa(maxCount))
	}
	if before != "" {
		// --skip=1 <sha>, not <sha>^: a caret takes only the first parent of a
		// merge, which would silently drop the side branch and diverge from the
		// order the previous page showed.
		args = append(args, before, "--skip=1")
	}
	// %h is derived in Go: git recomputes the abbreviation's uniqueness against
	// the whole object database on every call, which made it the priciest part.
	out, err := RunGit(repoPath, args...)
	if err != nil {
		return types.GitCommits{Commits: []types.GitCommit{}, IsGitRepository: isGitRepo(repoPath)}
	}
	// Room for the probe row on top of a page of matches.
	commits := make([]types.GitCommit, 0, limit+1)
	scanned := 0
	for _, line := range strings.Split(out, "\n") {
		if strings.TrimSpace(line) == "" {
			continue
		}
		// The subject is the only free-text field, so it is last and swallows
		// any separator that happens to appear inside it.
		f := strings.SplitN(line, "\x1f", 4)
		if len(f) < 4 {
			continue
		}
		commit := types.GitCommit{
			SHA:      f[0],
			ShortSHA: shortenSHA(f[0]),
			Date:     f[1],
			Author:   f[2],
			Subject:  f[3],
		}
		if needle != "" {
			// The bound counts rows examined, not rows matched: a query that
			// matches nothing must still stop, since walking history is the cost
			// being bounded.
			scanned++
			if !commitMatches(commit, needle) {
				if scanned >= commitSearchMaxScan {
					break
				}
				continue
			}
		}
		commits = append(commits, commit)
		if len(commits) > limit {
			// Enough for this page plus proof of another; the walk stops here.
			break
		}
	}
	next := ""
	hasMore := len(commits) > limit
	if hasMore {
		// Drop the probe row; the cursor is the last row actually returned.
		commits = commits[:limit]
		next = commits[limit-1].SHA
	}
	return types.GitCommits{Commits: commits, IsGitRepository: true, NextCursor: next, HasMore: hasMore}
}

// commitMatches reports whether one commit matches a lowercased needle.
//
// Subject, author and sha: the three things a row shows, so anything visible in
// the list is findable and nothing invisible matches. The clients no longer
// filter, so this is the single definition of what a query means.
func commitMatches(commit types.GitCommit, needle string) bool {
	if strings.Contains(strings.ToLower(commit.Subject), needle) {
		return true
	}
	if strings.Contains(strings.ToLower(commit.Author), needle) {
		return true
	}
	// A full sha is matched by prefix, so typing the first characters of the
	// sha a user copied out of a terminal finds it.
	return strings.HasPrefix(strings.ToLower(commit.SHA), needle)
}

// shortenSHA renders git's default 7-character abbreviation from a full SHA.
// The picker only displays it; a short SHA sent back is validated and resolved
// by git itself, so git keeps ownership of uniqueness at lookup time.
func shortenSHA(sha string) string {
	const shortLen = 7
	if len(sha) <= shortLen {
		return sha
	}
	return sha[:shortLen]
}

// GetCommitDiff returns one commit's patch, or one file's patch from it.
//
// -m --first-parent is not decoration: git show prints nothing at all for a
// --no-ff merge, so every merge commit would otherwise open an empty patch.
func (s *GitService) GetCommitDiff(repoPath, sha, filePath string) (string, error) {
	if err := validateSHA(sha); err != nil {
		return "", err
	}
	abs := ""
	if filePath != "" {
		abs, _ = filepath.Abs(filePath)
	}
	// Both key parts name immutable objects, so a hit never needs revalidating
	// against the repo — only the TTL bounds it. A failure is not cached, so a
	// broken repo keeps reporting the error until it is fixed.
	return s.diffs.getOrFill(sha+"\x00"+abs, "", commitObjectTTL, func() (string, error) {
		args := commitDiffArgs(sha, abs)
		out, err := RunGit(repoPath, args...)
		if err != nil || abs == "" {
			return out, err
		}
		return withRenameSource(repoPath, out, abs, args, commitDiffArgs(sha, "")...), nil
	})
}

func commitDiffArgs(sha, abs string) []string {
	args := []string{"--no-pager", "show", "--format=", "--no-ext-diff",
		"-m", "--first-parent", sha}
	if abs != "" {
		args = append(args, "--", abs)
	}
	return args
}

// GetCommitFiles lists the files a commit touched, with numstat counts.
//
// One process, not two: --raw and --numstat emit sequentially in a single
// git show, whereas --name-status swallows --numstat entirely. Measured on a
// real repo, the pair cost ~8.8ms against ~5.4ms for the combined call.
func (s *GitService) GetCommitFiles(repoPath, sha string) ([]types.GitFileEntry, error) {
	if err := validateSHA(sha); err != nil {
		return nil, err
	}
	return s.files.getOrFill(sha, "", commitObjectTTL, func() ([]types.GitFileEntry, error) {
		out, err := RunGit(repoPath, "--no-pager", "show", "--format=",
			"--raw", "--numstat", "-z", "-m", "--first-parent", sha)
		if err != nil {
			return nil, err
		}
		return parseCommitRecords(repoPath, out), nil
	})
}

// parseCommitRecords reads the combined --raw --numstat -z stream: a block of
// raw records, then a block of numstat records, in the same order.
//
// With -z and a rename, both blocks carry the old and new paths as separate
// NUL records, so nothing needs un-quoting and git never gets to compact a
// rename into the ambiguous "dir/{a => b}" form used in the non-NUL output.
func parseCommitRecords(repoPath, out string) []types.GitFileEntry {
	records := splitNUL(out)

	// Pass 1: statuses, in order, consuming each record's path fields.
	files := make([]types.GitFileEntry, 0, len(records)/2)
	rels := make([]string, 0, len(records)/2)
	seen := make(map[string]bool)
	for i := 0; i < len(records); i++ {
		if !strings.HasPrefix(records[i], ":") {
			continue
		}
		entry, rel, consumed := parseRawRecord(repoPath, records, i)
		if consumed == 0 {
			// Malformed: stop rather than resynchronize into the numstat block.
			return files
		}
		// The loop increments too, so step back one to land after the paths.
		i += consumed - 1
		if seen[entry.Path] {
			continue
		}
		seen[entry.Path] = true
		files = append(files, entry)
		rels = append(rels, rel)
	}

	// Pass 2: counts. Numstat reports repo-relative paths, so join on those.
	counts := parseNumstatRecords(records)
	for i := range files {
		if stats, ok := counts[rels[i]]; ok {
			files[i].Additions, files[i].Deletions = stats[0], stats[1]
		}
	}
	return files
}

// parseRawRecord reads one ":<old-mode> <new-mode> <old-sha> <new-sha> <status>"
// record plus its NUL-separated path(s). It returns the entry, the repo-relative
// path the numstat block will key on, and how many records it consumed.
func parseRawRecord(repoPath string, records []string, i int) (types.GitFileEntry, string, int) {
	fields := strings.Fields(records[i])
	if len(fields) < 5 {
		return types.GitFileEntry{}, "", 0
	}
	status := fields[4]
	if status == "" || i+1 >= len(records) {
		return types.GitFileEntry{}, "", 0
	}
	rel, consumed := records[i+1], 2
	// A rename or copy carries the old path before the new one; the entry
	// keeps the new path, which is what the viewer and diff lookup use.
	if status[0] == 'R' || status[0] == 'C' {
		if i+2 >= len(records) {
			return types.GitFileEntry{}, "", 0
		}
		rel, consumed = records[i+2], 3
	}
	return types.GitFileEntry{
		Path:   absIn(repoPath, rel),
		Status: normalizeStatus(status[0]),
	}, rel, consumed
}

// parseNumstatRecords reads "<add>\t<del>\t<path>" records. A rename reports
// the counts against an empty path followed by the old and new paths.
func parseNumstatRecords(records []string) map[string][2]int64 {
	counts := make(map[string][2]int64, len(records)/2)
	for i := 0; i < len(records); i++ {
		fields := strings.SplitN(records[i], "\t", 3)
		if len(fields) < 2 {
			continue
		}
		path := ""
		switch {
		case len(fields) == 3 && fields[2] != "":
			path = fields[2]
		case i+2 < len(records):
			path = records[i+2]
			i += 2
		default:
			continue
		}
		counts[path] = [2]int64{parseNumstatCount(fields[0]), parseNumstatCount(fields[1])}
	}
	return counts
}

// parseNumstatCount reads one count; binary files report "-" and count as 0.
func parseNumstatCount(s string) int64 {
	n, err := strconv.ParseInt(strings.TrimSpace(s), 10, 64)
	if err != nil {
		return 0
	}
	return n
}

// splitNUL splits -z output on NUL and drops the trailing empty record.
func splitNUL(out string) []string {
	parts := strings.Split(out, "\x00")
	if n := len(parts); n > 0 && parts[n-1] == "" {
		parts = parts[:n-1]
	}
	return parts
}

// validateSHA keeps a ref name from becoming a git flag and keeps a hex
// prefix bounded. Anything else is a client bug, not a lookup.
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
// GET /api/git/status already uses for its file entries. An empty repoPath
// means the path is already absolute.
func absIn(repoPath, rel string) string {
	if repoPath == "" || filepath.IsAbs(rel) {
		return rel
	}
	abs, err := filepath.Abs(filepath.Join(repoPath, rel))
	if err != nil {
		return rel
	}
	return abs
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
