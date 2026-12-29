package remote

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// A project's older history is most of its size and rarely needed to work on
// it, so another server gets the recent commits only. The commits where history
// was cut are listed in the hub's shallow file, as git does for a shallow clone.
// The rest is sent when the agent asks for it.

const (
	// recentCommits are sent at least, and all commits when there are not many
	// more than that. More than one costs next to nothing: the files as they are
	// now are nearly all of the size.
	recentCommits = 50
	// catchUpCommits is how far behind another server's copy may be and still
	// get every commit in between.
	catchUpCommits = 2000
	// smallProject is the size of a repository that is always sent whole.
	smallProject = 10 << 20
)

const refOlder = "refs/console/older/"

// bases are the commits where the project's branch left the branches it will
// probably be merged into or rebased on.
func (p *project) bases(ctx context.Context) []string {
	var refs []string
	add := func(ref string) {
		if ref != "" && !slices.Contains(refs, ref) {
			refs = append(refs, ref)
		}
	}
	main, _ := projectGit(ctx, p.top, "symbolic-ref", "-q", "refs/remotes/origin/HEAD")
	add(main)
	for _, ref := range []string{"refs/remotes/origin/main", "refs/remotes/origin/master", "refs/heads/main", "refs/heads/master", "@{upstream}"} {
		add(ref)
	}
	// Written by the GitHub command line and by VS Code for a stacked branch.
	for _, name := range []string{"gh-merge-base", "vscode-merge-base"} {
		if base := p.config["branch."+p.branch+"."+name]; p.branch != "" && !strings.HasPrefix(base, "-") {
			add(base)
			if base != "" {
				add("refs/remotes/origin/" + base)
			}
		}
	}
	var out []string
	for _, ref := range refs {
		at, err := projectGit(ctx, p.top, "merge-base", p.head, ref)
		if err == nil && commitPattern.MatchString(at) && !slices.Contains(out, at) {
			out = append(out, at)
		}
	}
	return out
}

// recent picks how much history to send to a server that has the commits in
// have: cuts are the commits it ends at, or none when all of it goes.
func (p *project) recent(ctx context.Context, w workTree, have []string) (cuts []string, err error) {
	if p.head == "" || p.size < smallProject {
		return nil, nil
	}
	not := make([]string, len(have))
	for i, id := range have {
		not[i] = "^" + id
	}
	var need []string
	for _, base := range p.bases(ctx) {
		at, err := w.git(ctx, append([]string{"rev-list", "-n", "1", base}, not...)...)
		if err != nil {
			return nil, err
		}
		if strings.TrimSpace(at) != "" {
			need = append(need, base)
		}
	}
	enough, slack := recentCommits, recentCommits
	if len(have) > 0 {
		enough = catchUpCommits
	}

	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	cmd := exec.CommandContext(ctx, "git", w.args(append([]string{"rev-list", "--parents", p.head}, not...))...)
	cmd.Dir, cmd.Env = w.dir, w.env()
	pipe, err := cmd.StdoutPipe()
	if err != nil {
		return nil, err
	}
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	// git lists a commit only after one of its children, so any first part of
	// the list hangs together.
	type entry struct {
		id      string
		parents []string
	}
	var list []entry
	upTo, all := 0, false
	lines := bufio.NewScanner(pipe)
	lines.Buffer(nil, 1<<20)
	for {
		if !lines.Scan() {
			all = lines.Err() == nil
			break
		}
		ids := strings.Fields(lines.Text())
		if len(ids) == 0 {
			continue
		}
		list = append(list, entry{ids[0], ids[1:]})
		need = slices.DeleteFunc(need, func(id string) bool { return id == ids[0] })
		if upTo == 0 && len(list) >= enough && len(need) == 0 {
			upTo = len(list)
		}
		if upTo > 0 && len(list) >= upTo+slack {
			break
		}
	}
	if all {
		return nil, cmd.Wait()
	}
	cancel()
	_ = cmd.Wait()
	if upTo == 0 {
		return nil, errors.New("could not read the project's history")
	}
	in := map[string]bool{}
	for _, e := range list[:upTo] {
		in[e.id] = true
	}
	cut := map[string]bool{}
	for _, e := range list[:upTo] {
		var missing []string
		for _, id := range e.parents {
			if !in[id] {
				missing = append(missing, id)
			}
		}
		if len(missing) == 0 {
			continue
		}
		if len(missing) == len(e.parents) {
			cut[e.id] = true
			continue
		}
		// A cut drops all parents, and one of them leads to commits that are
		// sent. So the other side of the merge goes too and is cut there.
		for _, id := range missing {
			cut[id] = true
		}
	}
	for id := range cut {
		cuts = append(cuts, id)
	}
	slices.Sort(cuts)
	return cuts, nil
}

// parents reads a commit's parents as they were written, which git otherwise
// leaves out where history is cut. ok is false when the commit is not here.
func (w workTree) parents(ctx context.Context, commit string) (ids []string, ok bool) {
	if !commitPattern.MatchString(commit) {
		return nil, false
	}
	raw, err := w.git(ctx, "cat-file", "commit", commit)
	if err != nil {
		return nil, false
	}
	head, _, _ := strings.Cut(raw, "\n\n")
	for line := range strings.SplitSeq(head, "\n") {
		if id, found := strings.CutPrefix(line, "parent "); found {
			ids = append(ids, id)
		}
	}
	return ids, true
}

// complete reports whether commit and all its parents are here.
func (w workTree) complete(ctx context.Context, commit string) bool {
	ids, ok := w.parents(ctx, commit)
	return ok && !slices.ContainsFunc(ids, func(id string) bool { return !w.has(ctx, id) })
}

func (w workTree) cuts() []string {
	raw, _ := os.ReadFile(filepath.Join(w.gitDir, "shallow"))
	return strings.Fields(string(raw))
}

func (w workTree) setCuts(cuts []string) error {
	path := filepath.Join(w.gitDir, "shallow")
	if len(cuts) == 0 {
		err := os.Remove(path)
		if errors.Is(err, os.ErrNotExist) {
			err = nil
		}
		return err
	}
	part := path + "." + randomID()
	if err := os.WriteFile(part, []byte(strings.Join(cuts, "\n")+"\n"), 0o600); err != nil {
		return err
	}
	return os.Rename(part, path)
}

// addCuts tells the repository where history ends. Commits it has in full are
// left alone.
func (w workTree) addCuts(ctx context.Context, more []string) error {
	cuts := w.cuts()
	n := len(cuts)
	for _, id := range more {
		if commitPattern.MatchString(id) && !slices.Contains(cuts, id) && !w.complete(ctx, id) {
			cuts = append(cuts, id)
		}
	}
	if len(cuts) == n {
		return nil
	}
	return w.setCuts(cuts)
}

// joinCuts forgets the cuts whose older history is here now.
func (w workTree) joinCuts(ctx context.Context) error {
	cuts := w.cuts()
	left := slices.DeleteFunc(slices.Clone(cuts), func(id string) bool { return w.complete(ctx, id) })
	if len(left) == len(cuts) {
		return nil
	}
	return w.setCuts(left)
}

// asSeenBy is the repository with its history cut where the other server's is,
// so that git works out what that server lacks correctly.
func (w workTree) asSeenBy(peerID string, own, cuts []string) (workTree, error) {
	w.shallow = filepath.Join(w.gitDir, "seen-by-"+peerID)
	text := ""
	for _, id := range append(slices.Clone(own), cuts...) {
		text += id + "\n"
	}
	return w, os.WriteFile(w.shallow, []byte(text), 0o600)
}

// olderRequest brings the commits before the cuts.
type olderRequest struct {
	Project projectRef `json:"project"`
	Sha     string     `json:"sha"`
}

// sendOlder sends the history before the other server's cuts, as far as it is
// here. It reports how much that was, 0 when there was nothing to send.
func (s *Service) sendOlder(ctx context.Context, peer cloudauth.Peer, chat string, p project, w workTree, cuts []string, opts SyncOptions) (int64, error) {
	var tips []string
	for _, id := range cuts {
		if slices.Contains(p.shallow, id) || !w.complete(ctx, id) {
			continue
		}
		parents, _ := w.parents(ctx, id)
		for _, tip := range parents {
			if !slices.Contains(tips, tip) {
				tips = append(tips, tip)
			}
		}
	}
	if len(tips) == 0 {
		return 0, nil
	}
	slices.Sort(tips)
	file, sha, size, err := w.packedOlder(ctx, tips)
	if err != nil {
		return 0, err
	}
	if size > askAbove && !opts.Large {
		if opts.moving != nil {
			return 0, &tooLarge{size}
		}
		return 0, refusedf("the older history is %s. Ask the user first; if they agree, pass {fullHistory: true, confirmLarge: true}", utils.HumanBytes(int(size)))
	}
	if err := s.upload(ctx, peer, file, sha, size, opts.seen); err != nil {
		return 0, fmt.Errorf("sending the older history did not finish; the next try continues where it stopped: %w", err)
	}
	if err := s.do(ctx, peer, chat, "syncOlder", olderRequest{Project: p.ref, Sha: sha}, nil); err != nil {
		return 0, err
	}
	_ = os.Remove(file)
	return size, nil
}

func (w workTree) packedOlder(ctx context.Context, tips []string) (file, sha string, size int64, err error) {
	var refs strings.Builder
	for _, tip := range tips {
		ref := refOlder + tip
		if _, err := w.git(ctx, "update-ref", ref, tip); err != nil {
			return "", "", 0, err
		}
		defer w.git(context.WithoutCancel(ctx), "update-ref", "-d", ref)
		refs.WriteString(ref + "\n")
	}
	return w.bundleOnce(ctx, "older-", strings.Join(tips, ","), refs.String())
}

// takeOlder puts older history that arrived under the commits that are here.
func (s *Service) takeOlder(ctx context.Context, peer cloudauth.Peer, in olderRequest) error {
	hub := workTree{gitDir: s.hubPath(peer.ID, in.Project)}
	defer s.lockHub(hub.gitDir)()
	if !isDir(hub.gitDir) {
		return refusedf("this project is not on that server yet")
	}
	file, err := s.inbox(peer.ID).verified(in.Sha)
	if err != nil {
		return err
	}
	if _, err := hub.git(ctx, "fetch", "-q", "--no-tags", "--no-write-fetch-head", file, "+"+refOlder+"*:"+refOlder+"*"); err != nil {
		return err
	}
	if err := hub.joinCuts(ctx); err != nil {
		return err
	}
	_ = os.Remove(file)
	refs, err := hub.git(ctx, "for-each-ref", "--format=delete %(refname)", refOlder)
	if err != nil {
		return err
	}
	if _, err := hub.gitIn(ctx, strings.NewReader(refs), "update-ref", "--stdin"); err != nil {
		return err
	}
	guests, _ := filepath.Glob(filepath.Join(s.Dir, "remote", "guests", "*.json"))
	for _, path := range guests {
		var ws workspace
		if ok, err := readJSON(path, &ws); err != nil || !ok || ws.Hub != hub.gitDir || !ws.Git {
			continue
		}
		if err := (workTree{gitDir: filepath.Join(ws.Dir, ".git"), dir: ws.Dir}).joinCuts(ctx); err != nil {
			slog.Warn("remote: could not extend a folder's git history", "dir", ws.Dir, "error", err)
		}
	}
	s.applyMu.Lock()
	defer s.applyMu.Unlock()
	all := map[string]kept{}
	if _, err := readJSON(s.keptPath(), &all); err != nil {
		return err
	}
	if mine, ok := all[keptKey(peer.ID, in.Project)]; ok && mine.Head != "" && isDir(mine.Dir) {
		repo := workTree{gitDir: filepath.Join(mine.Dir, ".git"), dir: mine.Dir}
		if len(repo.cuts()) > 0 {
			if _, err := repo.git(ctx, "fetch", "-q", "--no-tags", "--no-write-fetch-head", "--unshallow", hub.gitDir, mine.Head); err != nil {
				slog.Warn("remote: could not extend a saved project's git history", "dir", mine.Dir, "error", err)
			}
		}
	}
	return nil
}
