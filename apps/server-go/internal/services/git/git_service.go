// Git operations via the git CLI (status, diff, branches,
// checkout).
package git

import (
	"bufio"
	"bytes"
	"context"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

type GitService struct {
	mu       sync.Mutex
	inflight map[string]*statusCall

	commits valueCache[types.GitCommits]
	files   valueCache[[]types.GitFileEntry]
	diffs   valueCache[string]
}

// statusCall lets concurrent GetGitStatus calls for one repo share a single
// computation: several watchers on the same checkout used to each spawn their
// own git processes for identical results.
type statusCall struct {
	done   chan struct{}
	result types.GitStatusSummary
}

func NewGitService() *GitService {
	return &GitService{
		inflight: make(map[string]*statusCall),
		commits:  *newValueCache[types.GitCommits](commitLogMaxEntries),
		files:    *newValueCache[[]types.GitFileEntry](commitObjectMaxEntries),
		diffs:    *newValueCache[string](commitObjectMaxEntries),
	}
}

// runGit runs a git command in dir and returns its stdout. On failure the
// error carries git's stderr — without it a caller only sees "exit status
// 128/255", which tells neither the user nor the retry logic what went wrong.
func RunGit(dir string, args ...string) (string, error) {
	return runGitCtx(context.Background(), dir, args...)
}

// runGitCtx is runGit with cancellation. Best-effort callers give it a
// deadline so a pathological repo (or a slow volume) can never stall the
// operation they are piggy-backing on.
func runGitCtx(ctx context.Context, dir string, args ...string) (string, error) {
	cmd := exec.CommandContext(ctx, "git", args...)
	cmd.Dir = dir
	// GIT_OPTIONAL_LOCKS=0 is the env equivalent of --no-optional-locks for the
	// subcommands that take no such flag. Ordering git's lifecycles from the
	// exec layer means every read path gets it, and reads never contend with
	// the user's own git commands for the index lock.
	cmd.Env = append(os.Environ(), "GIT_OPTIONAL_LOCKS=0")
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		if msg := strings.TrimSpace(stderr.String()); msg != "" {
			return string(out), fmt.Errorf("%w: %s", err, msg)
		}
	}
	return string(out), err
}

// gitProgress matches git's own progress lines, e.g.
// "Receiving objects:  45% (90/200), 1.20 MiB | 2.00 MiB/s".
var gitProgress = regexp.MustCompile(`^(?:remote: )?([A-Z][a-z ]+):\s+(\d+)% `)

// RunGitProgress runs a long git command (one given --progress) and reports
// each phase and percentage as git prints it. The error carries git's stderr
// without the progress lines.
func RunGitProgress(dir string, onProgress func(phase string, percent int), args ...string) error {
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), "GIT_OPTIONAL_LOCKS=0")
	stderr, err := cmd.StderrPipe()
	if err != nil {
		return err
	}
	if err := cmd.Start(); err != nil {
		return err
	}
	var kept []string
	lines := bufio.NewScanner(stderr)
	lines.Split(scanProgressLines)
	for lines.Scan() {
		line := strings.TrimSpace(lines.Text())
		if m := gitProgress.FindStringSubmatch(line); m != nil {
			percent, _ := strconv.Atoi(m[2])
			onProgress(m[1], percent)
		} else if line != "" {
			kept = append(kept, line)
		}
	}
	// A line too long to scan stops the loop; git must still be drained or it
	// blocks on a full pipe.
	_, _ = io.Copy(io.Discard, stderr)
	if err := cmd.Wait(); err != nil {
		if len(kept) > 0 {
			return fmt.Errorf("%w: %s", err, strings.Join(kept, "\n"))
		}
		return err
	}
	return nil
}

// scanProgressLines splits on \r as well as \n: git redraws one progress line
// in place and only ends it with \n when the phase is over.
func scanProgressLines(data []byte, atEOF bool) (int, []byte, error) {
	if i := bytes.IndexAny(data, "\r\n"); i >= 0 {
		return i + 1, data[:i], nil
	}
	if atEOF && len(data) > 0 {
		return len(data), data, nil
	}
	return 0, nil, nil
}

// repoCommonDir is where git keeps a repository's shared state: the index, the
// object database, refs, and packed-refs. It changes on commit, fetch, and
// index write, and never on a read — which makes it the cheapest usable
// validity token for anything cached about a repo.
//
// Resolved by reading .git rather than asking git: `rev-parse
// --git-common-dir` costs ~2.5ms of fork/exec, which would make a cached read
// more expensive than the uncached one it replaces.
func repoCommonDir(dir string) string {
	if dir == "" {
		return ""
	}
	dir, err := filepath.Abs(dir)
	if err != nil {
		return ""
	}
	dotGit := filepath.Join(dir, ".git")
	info, err := os.Stat(dotGit)
	if err != nil {
		return ""
	}
	if info.IsDir() {
		return dotGit
	}
	// A linked worktree: .git is a file pointing at
	// <main>/.git/worktrees/<name>, so the shared dir is two levels up.
	raw, err := os.ReadFile(dotGit)
	if err != nil {
		return ""
	}
	link, ok := strings.CutPrefix(strings.TrimSpace(string(raw)), "gitdir:")
	if !ok {
		return ""
	}
	gitDir := strings.TrimSpace(link)
	if !filepath.IsAbs(gitDir) {
		gitDir = filepath.Join(dir, gitDir)
	}
	return filepath.Dir(filepath.Dir(filepath.Clean(gitDir)))
}

// refStamp fingerprints what the commit log depends on, without running git:
// the current branch's loose ref plus packed-refs. A commit, checkout, reset,
// or fetch changes at least one of them, so a matching stamp really does mean
// the history is unchanged.
//
// The indirection through HEAD matters: statting the .git directory would
// miss a ref whose content was rewritten in place, and statting every loose
// ref would scale with the branch count.
func refStamp(repoPath string) string {
	common := repoCommonDir(repoPath)
	if common == "" {
		return ""
	}
	packed := fileStamp(filepath.Join(common, "packed-refs"))
	head, err := os.ReadFile(filepath.Join(common, "HEAD"))
	if err != nil {
		return packed
	}
	// "ref: refs/heads/main" for a branch, or a raw SHA on a detached HEAD
	// (where the SHA itself is the stamp, since it is what moved).
	target := strings.TrimSpace(string(head))
	ref, ok := strings.CutPrefix(target, "ref: ")
	if !ok {
		return packed + "|" + target
	}
	return packed + "|" + fileStamp(filepath.Join(common, filepath.FromSlash(strings.TrimSpace(ref))))
}

// fileStamp renders one file's mtime and size, or "" when it is absent — a
// ref that does not exist yet must not look like a match for one that does.
func fileStamp(path string) string {
	if path == "" {
		return ""
	}
	info, err := os.Stat(path)
	if err != nil {
		return ""
	}
	return strconv.FormatInt(info.ModTime().UnixNano(), 36) + ":" +
		strconv.FormatInt(info.Size(), 36)
}

// GetGitStatus returns branch + porcelain file entries with numstat deltas.
// It runs two git processes (status and one combined numstat) instead of four,
// with --no-optional-locks so polling never contends with the user's own git
// commands for the index lock.
func (s *GitService) GetGitStatus(repoPath string) types.GitStatusSummary {
	s.mu.Lock()
	if call, ok := s.inflight[repoPath]; ok {
		s.mu.Unlock()
		<-call.done
		return call.result
	}
	call := &statusCall{done: make(chan struct{})}
	s.inflight[repoPath] = call
	s.mu.Unlock()

	call.result = s.computeGitStatus(repoPath)
	s.mu.Lock()
	delete(s.inflight, repoPath)
	s.mu.Unlock()
	close(call.done)
	return call.result
}

func (s *GitService) computeGitStatus(repoPath string) types.GitStatusSummary {
	statusOut, err := RunGit(repoPath, "--no-optional-locks", "status", "--porcelain=v1", "--branch", "-u")
	if err != nil {
		// Not a git repository or git failed — clean empty summary.
		return types.GitStatusSummary{Branch: "", Clean: true, Files: []types.GitFileEntry{}, IsGitRepository: false}
	}
	branch, statusOut := splitStatusBranch(statusOut)

	// Collected before the numstat sweep: `git diff HEAD` cannot see these, so
	// their counts have to be gathered a different way.
	var untracked []string
	for _, line := range strings.Split(statusOut, "\n") {
		if len(line) < 4 || line[0] != '?' || line[1] != '?' {
			continue
		}
		untracked = append(untracked, strings.TrimSpace(line[3:]))
	}
	numstat := s.numstatMap(repoPath, untracked)

	if branch == "" {
		branch = "main"
	}
	files := make([]types.GitFileEntry, 0)
	for _, line := range strings.Split(statusOut, "\n") {
		if strings.TrimSpace(line) == "" || len(line) < 4 {
			continue
		}
		indexStatus, workTreeStatus := line[0], line[1]
		rawFilePath := strings.TrimSpace(line[3:])
		filePath := rawFilePath
		if idx := strings.Index(rawFilePath, "->"); idx >= 0 {
			filePath = strings.TrimSpace(rawFilePath[idx+2:])
		}
		absPath, _ := filepath.Abs(filepath.Join(repoPath, filePath))

		var status types.GitFileStatus = "A"
		staged := false
		switch {
		case indexStatus == '?' && workTreeStatus == '?':
			// Untracked, but it reads as a new file here: the row shows it with
			// its whole contents added, so "?" would be a second, needless
			// vocabulary for the same thing.
			status = "A"
		case indexStatus == 'A' || workTreeStatus == 'A':
			status, staged = "A", indexStatus == 'A'
		case indexStatus == 'M' || workTreeStatus == 'M':
			status, staged = "M", indexStatus == 'M'
		case indexStatus == 'D' || workTreeStatus == 'D':
			status, staged = "D", indexStatus == 'D'
		case indexStatus == 'R' || workTreeStatus == 'R':
			status = "R"
		}
		stats, ok := numstat[filePath]
		if !ok {
			stats, ok = numstat[rawFilePath]
		}
		additions, deletions := int64(0), int64(0)
		if ok {
			additions, deletions = stats[0], stats[1]
		}
		files = append(files, types.GitFileEntry{
			Path: absPath, Status: status, Staged: staged,
			Additions: additions, Deletions: deletions,
		})
	}
	return types.GitStatusSummary{Branch: branch, Clean: len(files) == 0, Files: files, IsGitRepository: true}
}

// numstatMap returns per-file added/deleted line counts for everything that
// differs from HEAD (staged and unstaged together). A repo with no commits has
// no HEAD, so the map is simply empty there.
func (s *GitService) numstatMap(repoPath string, untracked []string) map[string][2]int64 {
	m := make(map[string][2]int64)
	if out, err := RunGit(repoPath, "--no-optional-locks", "diff", "HEAD", "--numstat"); err == nil {
		parseNumstat(out, m)
	}
	// HEAD cannot see an untracked file, so `git diff HEAD` says nothing about it
	// and the row fell back to 0/0 — which the pill drew as a blank chip. Diffing
	// those paths against an empty directory gives their real counts, whole file
	// as additions.
	parseNumstat(s.untrackedNumstat(repoPath, untracked), m)
	return m
}

// untrackedNumstat is one `--no-index` per directory holding untracked files,
// not one per file.
//
// `--no-index` takes directories on both sides and reports every file beneath
// them, so a thousand new files in one folder cost one process. Measured: 15
// files over two directories in ~6.7ms total.
func (s *GitService) untrackedNumstat(repoPath string, untracked []string) string {
	if len(untracked) == 0 {
		return ""
	}
	// The empty "old" side. One temp dir serves every call in this sweep.
	empty, err := os.MkdirTemp("", "console-numstat-")
	if err != nil {
		return ""
	}
	defer os.RemoveAll(empty)
	empty += string(os.PathSeparator)

	var out strings.Builder
	// Relative to the repo: an absolute target makes git print the pair as
	// "{/dev/null => /abs/path}", which is not the form parsed here.
	for _, dir := range untrackedDirs(untracked) {
		// Exits 1 whenever the sides differ, which is the point of the call.
		if text, _ := RunGit(repoPath, "diff", "--no-index", "--numstat", empty, dir); text != "" {
			out.WriteString(text)
		}
	}
	// A file at the repo root is compared to /dev/null instead: git only batches
	// when both sides are directories, and pointing this at "." would drag in
	// .git and every tracked file.
	for _, file := range untrackedRootFiles(untracked) {
		if text, _ := RunGit(repoPath, "diff", "--no-index", "--numstat", os.DevNull, file); text != "" {
			out.WriteString(text)
		}
	}
	return out.String()
}

// untrackedDirs reduces untracked paths to the shallowest directories holding
// them, so a folder of new files costs one call rather than one per file.
func untrackedDirs(paths []string) []string {
	dirs := make(map[string]bool)
	for _, p := range paths {
		if dir := filepath.Dir(p); dir != "." && dir != "" {
			dirs[dir] = true
		}
	}
	// Drop any directory already covered by one of its ancestors: one
	// `--no-index` on the parent reports everything beneath it.
	targets := make([]string, 0, len(dirs))
	for dir := range dirs {
		covered := false
		for other := range dirs {
			if other != dir && strings.HasPrefix(dir, other+"/") {
				covered = true
				break
			}
		}
		if !covered {
			targets = append(targets, dir)
		}
	}
	sort.Strings(targets)
	return targets
}

// untrackedRootFiles are the untracked paths sitting directly in the repo root.
func untrackedRootFiles(paths []string) []string {
	var files []string
	for _, p := range paths {
		if dir := filepath.Dir(p); dir == "." || dir == "" {
			files = append(files, p)
		}
	}
	return files
}

// splitStatusBranch pulls the "## branch...upstream [ahead 1]" header line
// off `status --branch` output and returns the branch name plus the file lines.
func splitStatusBranch(out string) (string, string) {
	header, rest, _ := strings.Cut(out, "\n")
	if !strings.HasPrefix(header, "## ") {
		return "", out
	}
	name := strings.TrimPrefix(header, "## ")
	switch {
	case strings.HasPrefix(name, "No commits yet on "):
		name = strings.TrimPrefix(name, "No commits yet on ")
	case strings.HasPrefix(name, "HEAD (no branch)"):
		name = "HEAD"
	}
	if i := strings.Index(name, "..."); i >= 0 {
		name = name[:i]
	}
	if i := strings.IndexByte(name, ' '); i >= 0 {
		name = name[:i]
	}
	return strings.TrimSpace(name), rest
}

func parseNumstat(out string, m map[string][2]int64) {
	for _, line := range strings.Split(out, "\n") {
		// Split on tabs, not whitespace: a `--no-index` path field reads
		// "/dev/null => dir/file", and Fields would cut it at the spaces and key
		// the entry "/dev/null".
		parts := strings.SplitN(strings.TrimSuffix(line, "\r"), "\t", 3)
		if len(parts) < 3 {
			continue
		}
		var add, del int64
		// Binary files show "-" for both counts.
		if parts[0] != "-" {
			add, _ = strconv.ParseInt(parts[0], 10, 64)
		}
		if parts[1] != "-" {
			del, _ = strconv.ParseInt(parts[1], 10, 64)
		}
		m[numstatPath(parts[2])] = [2]int64{add, del}
	}
}

// numstatPath turns a numstat path field into the single path the rest of the
// code keys on.
//
// A `--no-index` diff has no shared root, so git prints the two sides as
// "/dev/null => path" — and for an absolute path it wraps the pair in braces,
// "{/dev/null => /abs/path}". Both must reduce to the file path, the same string
// `status` reports, or the lookup misses and the counts are silently lost.
func numstatPath(field string) string {
	field = strings.Trim(field, "{}")
	_, after, found := strings.Cut(field, " => ")
	if !found {
		return field
	}
	// The right side is the real file; strip the /dev/null it is compared to.
	return strings.TrimSpace(after)
}

// GetDiff returns the unified diff for the repo or a single file.
//
// Cached for a short window keyed on the index stat plus the file's own stat.
// The index stamp covers staged changes and any git-side write; the file stamp
// covers a plain unstaged edit, which leaves the index untouched. Together
// they are what makes reopening the same working-tree diff free without ever
// showing a stale patch after an edit.
func (s *GitService) GetDiff(repoPath string, filePath string) (string, error) {
	abs, _ := filepath.Abs(filePath)
	key := repoPath + "\x00" + abs
	stamp := worktreeStamp(repoPath, abs)
	return s.diffs.getOrFill(key, stamp, worktreeDiffTTL, func() (string, error) {
		return s.readDiff(repoPath, filePath)
	})
}

// worktreeStamp fingerprints the state an unstaged or staged diff depends on.
func worktreeStamp(repoPath, filePath string) string {
	common := repoCommonDir(repoPath)
	stamp := ""
	if common != "" {
		stamp = fileStamp(filepath.Join(common, "index"))
	}
	if filePath != "" {
		stamp += "|" + fileStamp(filePath)
	}
	return stamp
}

func (s *GitService) readDiff(repoPath string, filePath string) (string, error) {
	cwd := repoPath
	if filePath != "" && repoPath == "" {
		abs, _ := filepath.Abs(filePath)
		if root, err := RunGit(filepath.Dir(abs), "rev-parse", "--show-toplevel"); err == nil {
			cwd = strings.TrimSpace(root)
		} else {
			cwd = filepath.Dir(abs)
		}
	}

	// Untracked is decided first, not as a fallback. HEAD has never seen such a
	// file, so there is no commit-ranged diff to find, and asking for one only
	// tells us nothing. It used to be reached only when the whole-tree diff came
	// back empty — which is never true in a repo with any other edit — so the
	// row showed an unrelated file's patch, or nothing at all.
	if filePath != "" && isUntracked(cwd, filePath) {
		return untrackedDiff(cwd, filePath)
	}

	args := []string{"diff", "HEAD"}
	if filePath != "" {
		abs, _ := filepath.Abs(filePath)
		// A separate argv element: "HEAD -- \"<path>\"" as one string is not
		// a revision, so git refused it and the caller silently fell through to
		// the whole-tree diff below.
		args = append(args, "--", abs)
	}
	if out, err := RunGit(cwd, args...); err == nil && out != "" {
		return out, nil
	}
	// Only a whole-tree request (no path) falls back to the repo diff. With a
	// path, "nothing differs" is the answer, and handing back every other
	// modified file would misattribute them to this row.
	if filePath != "" {
		return "", nil
	}
	return RunGit(cwd, "diff")
}

// isUntracked reports whether git has never seen this path.
func isUntracked(cwd, filePath string) bool {
	status, err := RunGit(cwd, "status", "--porcelain", "--", filePath)
	if err != nil {
		return false
	}
	return strings.HasPrefix(strings.TrimSpace(status), "??")
}

// untrackedDiff renders a file HEAD does not know as a whole-file addition.
//
// `git diff --no-index` is the tool for this: with /dev/null as the old side
// every line reads as added, which is exactly what "new file" means. It exits 1
// when the files differ — that is its documented "differences found" signal,
// not a failure — so the output is taken whatever the exit code.
func untrackedDiff(cwd, filePath string) (string, error) {
	out, err := RunGit(cwd, "diff", "--no-index", "/dev/null", filePath)
	if out != "" {
		return out, nil
	}
	return "", err
}

// ListBranches lists local branches with the checked-out one marked, then
// remote-tracking branches (origin/…, origin/HEAD skipped) marked Remote.
// Remotes matter as worktree base choices — a branch that exists only on
// the remote is still a valid cut point after a fetch.
func (s *GitService) ListBranches(repoPath string) types.GitBranchesResponse {
	if isRepo, err := RunGit(repoPath, "rev-parse", "--is-inside-work-tree"); err != nil || strings.TrimSpace(isRepo) != "true" {
		return types.GitBranchesResponse{Branches: []types.GitBranchInfo{}, IsGitRepository: false}
	}
	out, _ := RunGit(repoPath, "branch", "--format=%(refname:short)")
	currentOut, _ := RunGit(repoPath, "rev-parse", "--abbrev-ref", "HEAD")
	current := strings.TrimSpace(currentOut)
	branches := make([]types.GitBranchInfo, 0)
	for _, name := range strings.Split(out, "\n") {
		name = strings.TrimSpace(name)
		if name == "" {
			continue
		}
		branches = append(branches, types.GitBranchInfo{Name: name, Current: name == current})
	}
	remoteOut, _ := RunGit(repoPath, "branch", "-r", "--format=%(refname:short)")
	for _, name := range strings.Split(remoteOut, "\n") {
		name = strings.TrimSpace(name)
		if name == "" || name == "origin/HEAD" || strings.HasSuffix(name, "/HEAD") {
			continue
		}
		branches = append(branches, types.GitBranchInfo{Name: name, Remote: true})
	}
	return types.GitBranchesResponse{Branches: branches, IsGitRepository: true}
}

func (s *GitService) CheckoutBranch(repoPath, branch string) error {
	_, err := RunGit(repoPath, "switch", branch)
	return err
}
