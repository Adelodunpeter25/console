package remote

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"slices"
	"strings"
)

// Code travels between servers as git objects. Both ends keep their own bare
// repository and index beside the project, so the project's index, refs and
// object store are never written to.

var commitPattern = regexp.MustCompile(`^[0-9a-f]{40}([0-9a-f]{24})?$`)

// workTree is a folder seen through a repository of ours.
type workTree struct {
	gitDir string
	dir    string
	index  string
	// crlf is the project's core.autocrlf, so that files hash the same way
	// here as in the project's own repository.
	crlf string
	// shallow, when set, is a file that says where history ends, in place of
	// the repository's own.
	shallow string
}

func (w workTree) env() []string {
	env := gitEnv(w.index)
	if w.shallow != "" {
		env = append(env, "GIT_SHALLOW_FILE="+w.shallow)
	}
	return env
}

func gitEnv(index string) []string {
	env := make([]string, 0, len(os.Environ())+8)
	for _, entry := range os.Environ() {
		if !strings.HasPrefix(entry, "GIT_") {
			env = append(env, entry)
		}
	}
	// Fixed identity and time make the same content give the same commit id.
	env = append(env, "LC_ALL=C", "GIT_TERMINAL_PROMPT=0", "GIT_LITERAL_PATHSPECS=1",
		"GIT_AUTHOR_NAME=Console", "GIT_AUTHOR_EMAIL=console@localhost", "GIT_AUTHOR_DATE=1700000000 +0000",
		"GIT_COMMITTER_NAME=Console", "GIT_COMMITTER_EMAIL=console@localhost", "GIT_COMMITTER_DATE=1700000000 +0000")
	if index != "" {
		env = append(env, "GIT_INDEX_FILE="+index)
	}
	return env
}

func (w workTree) args(args []string) []string {
	crlf := w.crlf
	if crlf == "" {
		crlf = "false"
	}
	all := []string{"-c", "core.hooksPath=" + os.DevNull, "-c", "gc.auto=0", "-c", "core.quotePath=false",
		"-c", "core.autocrlf=" + crlf, "-c", "core.safecrlf=false", "-c", "core.fsmonitor=false",
		"-c", "advice.addEmbeddedRepo=false"}
	switch runtime.GOOS {
	case "windows":
		all = append(all, "-c", "core.fileMode=false", "-c", "core.symlinks=false", "-c", "core.ignoreCase=true", "-c", "core.longPaths=true")
	case "darwin":
		all = append(all, "-c", "core.ignoreCase=true", "-c", "core.precomposeUnicode=true")
	}
	all = append(all, "--git-dir="+w.gitDir)
	if w.dir != "" {
		all = append(all, "--work-tree="+w.dir)
	}
	return append(all, args...)
}

func (w workTree) git(ctx context.Context, args ...string) (string, error) {
	return w.gitIn(ctx, nil, args...)
}

func (w workTree) gitIn(ctx context.Context, stdin io.Reader, args ...string) (string, error) {
	dir := w.dir
	if dir == "" {
		dir = w.gitDir
	}
	return runGit(ctx, dir, w.env(), stdin, w.args(args)...)
}

func runGit(ctx context.Context, dir string, env []string, stdin io.Reader, args ...string) (string, error) {
	cmd := exec.CommandContext(ctx, "git", args...)
	cmd.Dir, cmd.Env, cmd.Stdin = dir, env, stdin
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		if ctx.Err() != nil {
			return "", context.Cause(ctx)
		}
		if msg := strings.TrimSpace(stderr.String()); msg != "" {
			return string(out), fmt.Errorf("git: %w: %s", err, clip(msg, 1000))
		}
		return string(out), fmt.Errorf("git: %w", err)
	}
	return string(out), nil
}

// projectGit runs git in the user's own checkout, for reading only.
func projectGit(ctx context.Context, dir string, args ...string) (string, error) {
	out, err := runGit(ctx, dir, append(gitEnv(""), "GIT_OPTIONAL_LOCKS=0", "GIT_LITERAL_PATHSPECS=0"), nil, args...)
	return strings.TrimRight(out, "\r\n"), err
}

func (w workTree) init(ctx context.Context) error {
	if _, err := os.Stat(filepath.Join(w.gitDir, "HEAD")); err == nil {
		return nil
	}
	if err := os.MkdirAll(w.gitDir, 0o700); err != nil {
		return err
	}
	_, err := runGit(ctx, w.gitDir, gitEnv(""), nil, "init", "-q", "--bare", "--template=", w.gitDir)
	return err
}

// snapshot records the folder's files as a tree. Ignored files are left out
// unless named in force or already recorded by an earlier snapshot.
func (w workTree) snapshot(ctx context.Context, force []string) (string, error) {
	if _, err := w.git(ctx, "add", "-A", "--", "."); err != nil {
		return "", err
	}
	var present []string
	for _, rel := range force {
		if _, err := os.Lstat(filepath.Join(w.dir, filepath.FromSlash(rel))); err == nil {
			present = append(present, rel)
		}
	}
	if len(present) > 0 {
		list := strings.NewReader(strings.Join(present, "\x00") + "\x00")
		if _, err := w.gitIn(ctx, list, "add", "-f", "--pathspec-from-file=-", "--pathspec-file-nul"); err != nil {
			return "", err
		}
	}
	tree, err := w.git(ctx, "write-tree")
	if err != nil {
		return "", err
	}
	tree = strings.TrimSpace(tree)
	// Going through every file again is only worth it when something changed.
	checked := w.index + ".checked"
	if last, err := os.ReadFile(checked); err == nil && string(last) == tree {
		return tree, nil
	}
	entries, err := w.git(ctx, "ls-files", "-s", "-z")
	if err != nil {
		return "", err
	}
	for entry := range strings.SplitSeq(entries, "\x00") {
		if strings.HasPrefix(entry, "160000 ") {
			_, name, _ := strings.Cut(entry, "\t")
			return "", refusedf("%s is a git repository inside this project. Projects with submodules or nested repositories can't be sent to another server yet", name)
		}
	}
	return tree, os.WriteFile(checked, []byte(tree), 0o600)
}

func (w workTree) commit(ctx context.Context, tree string, parents ...string) (string, error) {
	args := []string{"commit-tree", tree, "-m", "Console snapshot"}
	for _, p := range parents {
		if p != "" {
			args = append(args, "-p", p)
		}
	}
	out, err := w.git(ctx, args...)
	return strings.TrimSpace(out), err
}

func (w workTree) treeOf(ctx context.Context, commit string) (string, error) {
	out, err := w.git(ctx, "rev-parse", "--verify", "-q", commit+"^{tree}")
	return strings.TrimSpace(out), err
}

func (w workTree) has(ctx context.Context, commit string) bool {
	if !commitPattern.MatchString(commit) {
		return false
	}
	_, err := w.git(ctx, "cat-file", "-e", commit+"^{commit}")
	return err == nil
}

// present returns those of the commits that are here.
func (w workTree) present(ctx context.Context, commits []string) ([]string, error) {
	commits = slices.DeleteFunc(slices.Clone(commits), func(id string) bool { return !commitPattern.MatchString(id) })
	if len(commits) == 0 {
		return nil, nil
	}
	out, err := w.gitIn(ctx, strings.NewReader(strings.Join(commits, "\n")+"\n"), "cat-file", "--batch-check=%(objectname) %(objecttype)")
	if err != nil {
		return nil, err
	}
	var found []string
	for line := range strings.SplitSeq(out, "\n") {
		if id, ok := strings.CutSuffix(line, " commit"); ok {
			found = append(found, id)
		}
	}
	return found, nil
}

// merge combines two trees that both started from base. Files changed on both
// sides in the same place are named in conflicts and hold both versions.
func (w workTree) merge(ctx context.Context, base, ours, theirs string) (tree string, conflicts []string, err error) {
	baseTree, err := w.treeOf(ctx, base)
	if err != nil {
		return "", nil, err
	}
	switch {
	case ours == theirs, theirs == baseTree:
		return ours, nil, nil
	case ours == baseTree:
		return theirs, nil, nil
	}
	a, err := w.commit(ctx, ours, base)
	if err != nil {
		return "", nil, err
	}
	b, err := w.commit(ctx, theirs, base)
	if err != nil {
		return "", nil, err
	}
	out, err := w.git(ctx, "merge-tree", "--write-tree", "-z", "--name-only", "--no-messages", a, b)
	var exit *exec.ExitError
	if err != nil && (!errors.As(err, &exit) || exit.ExitCode() != 1) {
		return "", nil, fmt.Errorf("could not combine the changes (this needs git 2.38 or newer): %w", err)
	}
	fields := strings.Split(strings.TrimRight(out, "\x00"), "\x00")
	if !commitPattern.MatchString(fields[0]) {
		return "", nil, errors.New("could not combine the changes: unexpected answer from git")
	}
	for _, name := range fields[1:] {
		if name != "" {
			conflicts = append(conflicts, name)
		}
	}
	return fields[0], conflicts, nil
}

// checkout moves the folder's files from one tree to another. The index must
// match the first tree and the files, which a snapshot has just made sure of;
// git refuses to overwrite anything it does not know.
func (w workTree) checkout(ctx context.Context, from, to string) error {
	if from == to {
		return nil
	}
	_, err := w.git(ctx, "read-tree", "-m", "-u", from, to)
	return err
}

func (w workTree) changedFiles(ctx context.Context, from, to string) ([]string, error) {
	out, err := w.git(ctx, "diff-tree", "-r", "-z", "--no-renames", "--name-only", from, to)
	if err != nil {
		return nil, err
	}
	var files []string
	for name := range strings.SplitSeq(out, "\x00") {
		if name != "" {
			files = append(files, name)
		}
	}
	return files, nil
}

// bundle writes what revs selects, one revision a line, to a file.
func (w workTree) bundle(ctx context.Context, path, revs string) error {
	_, err := w.gitIn(ctx, strings.NewReader(revs), "bundle", "create", "-q", path, "--stdin")
	return err
}

// revsFor selects commit, under ref, without what the other side has.
func (w workTree) revsFor(ctx context.Context, ref, commit string, have []string) (string, error) {
	if _, err := w.git(ctx, "update-ref", ref, commit); err != nil {
		return "", err
	}
	var revs strings.Builder
	revs.WriteString(ref + "\n")
	for _, id := range have {
		revs.WriteString("^" + id + "\n")
	}
	return revs.String(), nil
}

// unbundle brings a bundle's commit in under ref and checks that it is the
// expected one.
func (w workTree) unbundle(ctx context.Context, path, from, ref, commit string) error {
	bare := w
	bare.dir = ""
	if _, err := bare.git(ctx, "fetch", "-q", "--no-tags", "--no-write-fetch-head", "--update-shallow", path, "+"+from+":"+ref); err != nil {
		return err
	}
	got, err := bare.git(ctx, "rev-parse", "--verify", "-q", ref)
	if err != nil {
		return err
	}
	if strings.TrimSpace(got) != commit {
		return errors.New("the code that arrived is not what was announced")
	}
	return nil
}
