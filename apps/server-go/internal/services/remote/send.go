package remote

import (
	"context"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// askAbove is the transfer size the user is asked about first.
const askAbove = 1 << 30

// maxDiff bounds the diff shown to the agent.
const maxDiff = 200 << 10

// project is the chat's folder as it is now.
type project struct {
	ref    projectRef
	top    string
	sub    string
	head   string
	branch string
	crlf   string
	// objects and shallow come from the project's own repository.
	objects string
	shallow []string
	exclude string
	force   []string
	config  map[string]string
	// size is about what the repository takes up.
	size int64
}

// noProject says that a folder should not be sent anywhere.
type noProject struct{ error }

// inspect looks at the folder without changing anything in it.
func (s *Service) inspect(ctx context.Context, cwd string) (project, error) {
	var p project
	if strings.TrimSpace(cwd) == "" {
		return p, noProject{refusedf("this chat has no project folder")}
	}
	cwd, err := filepath.EvalSymlinks(cwd)
	if err != nil {
		return p, err
	}
	top, err := projectGit(ctx, cwd, "rev-parse", "--show-toplevel")
	isGit := err == nil && top != ""
	if isGit {
		p.top = filepath.FromSlash(top)
		if p.sub, err = filepath.Rel(p.top, cwd); err != nil {
			return p, err
		}
	} else {
		p.top, p.sub = cwd, "."
	}
	home, _ := os.UserHomeDir()
	if p.top == home || p.top == filepath.Dir(p.top) {
		return p, noProject{refusedf("%s is not a project folder: sending all of it to another server would copy everything in it", p.top)}
	}
	p.ref = projectRef{Name: filepath.Base(p.top), Git: isGit}
	if !isGit {
		p.ref.Key = s.ProjectKey("", p.top)
		p.exclude = strings.Join(utils.IgnoredPaths, "\n") + "\n"
		if found, err := filepath.Glob(filepath.Join(p.top, ".env*")); err == nil {
			for _, path := range found {
				p.force = append(p.force, filepath.Base(path))
			}
		}
		return p, nil
	}
	remote, _ := projectGit(ctx, p.top, "remote", "get-url", "origin")
	p.ref.Key = s.ProjectKey(remote, p.top)
	p.ref.Shared = strings.HasPrefix(p.ref.Key, "remote:")
	if p.ref.Shared {
		p.ref.URL = withoutCredentials(remote)
		p.ref.Name = filepath.Base(p.ref.Key)
	}
	return p, nil
}

// load reads the rest of what a snapshot needs from the project's repository.
func (p *project) load(ctx context.Context) error {
	if !p.ref.Git {
		return nil
	}
	list, err := projectGit(ctx, p.top, "config", "--list", "-z")
	if err != nil {
		return err
	}
	p.config = map[string]string{}
	for entry := range strings.SplitSeq(list, "\x00") {
		key, value, _ := strings.Cut(entry, "\n")
		p.config[key] = value
		if strings.HasPrefix(key, "remote.") && strings.HasSuffix(key, ".promisor") {
			return refusedf("this project is a partial clone, so its history is not all here to send. Run 'git fetch --refetch' without a filter, or clone it in full")
		}
	}
	if p.config["core.sparsecheckout"] == "true" {
		return refusedf("this project uses a sparse checkout, which can't be sent to another server yet")
	}
	p.crlf = p.config["core.autocrlf"]
	if !slices.Contains([]string{"true", "input", "false"}, p.crlf) {
		p.crlf = "false"
	}
	// Each of these goes through all files, so they run side by side.
	var scans errgroup
	scans.run(func() error { return p.refuseLFS(ctx) })
	var tracked string
	scans.run(func() (err error) {
		// Files that are tracked although a rule ignores them.
		tracked, err = projectGit(ctx, p.top, "ls-files", "-z", "--cached", "--ignored", "--exclude-standard")
		return err
	})
	var local []string
	scans.run(func() (err error) {
		local, err = gitsvc.CopiedIgnoredFiles(ctx, p.top)
		return err
	})
	defer scans.wait()
	p.head, _ = projectGit(ctx, p.top, "rev-parse", "--verify", "-q", "HEAD")
	p.branch, _ = projectGit(ctx, p.top, "symbolic-ref", "--short", "-q", "HEAD")
	path := func(name string) (string, error) {
		out, err := projectGit(ctx, p.top, "rev-parse", "--git-path", name)
		if err != nil {
			return "", err
		}
		if out = filepath.FromSlash(out); !filepath.IsAbs(out) {
			out = filepath.Join(p.top, out)
		}
		return out, nil
	}
	if p.objects, err = path("objects"); err != nil {
		return err
	}
	if file, err := path("shallow"); err == nil {
		if raw, err := os.ReadFile(file); err == nil {
			p.shallow = strings.Fields(string(raw))
		}
	}
	if file, err := path("info/exclude"); err == nil {
		raw, _ := os.ReadFile(file)
		p.exclude = string(raw)
	}
	if err := scans.wait(); err != nil {
		return err
	}
	for name := range strings.SplitSeq(tracked, "\x00") {
		if name != "" {
			p.force = append(p.force, name)
		}
	}
	p.force = append(p.force, local...)
	return nil
}

// errgroup runs functions side by side and keeps the first error.
type errgroup struct {
	wg   sync.WaitGroup
	once sync.Once
	err  error
}

func (g *errgroup) run(fn func() error) {
	g.wg.Add(1)
	go func() {
		defer crashreport.Recover()
		defer g.wg.Done()
		if err := fn(); err != nil {
			g.once.Do(func() { g.err = err })
		}
	}()
}

func (g *errgroup) wait() error {
	g.wg.Wait()
	return g.err
}

// measure finds out how large the project's repository is.
func (p *project) measure(ctx context.Context) {
	out, _ := projectGit(ctx, p.top, "count-objects", "-v")
	for line := range strings.SplitSeq(out, "\n") {
		key, value, _ := strings.Cut(line, ": ")
		if n, err := strconv.ParseInt(value, 10, 64); err == nil && (key == "size" || key == "size-pack") {
			p.size += n << 10
		}
	}
}

var lfsPattern = regexp.MustCompile(`(?m)^[^#\n]*\bfilter=lfs\b`)

func (p *project) refuseLFS(ctx context.Context) error {
	out, err := projectGit(ctx, p.top, "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", ".gitattributes", ":(glob)**/.gitattributes")
	if err != nil {
		return err
	}
	for name := range strings.SplitSeq(out, "\x00") {
		if name == "" {
			continue
		}
		if raw, err := os.ReadFile(filepath.Join(p.top, filepath.FromSlash(name))); err == nil && lfsPattern.Match(raw) {
			return refusedf("this project keeps large files in Git LFS, which can't be sent to another server yet")
		}
	}
	return nil
}

// withoutCredentials keeps a remote usable for whoever signs in there, without
// the token or password that may be written in it.
func withoutCredentials(remote string) string {
	if !strings.Contains(remote, "://") {
		return remote
	}
	u, err := url.Parse(remote)
	if err != nil {
		return ""
	}
	if u.User != nil {
		if name := u.User.Username(); u.Scheme == "ssh" && name != "" {
			u.User = url.User(name)
		} else {
			u.User = nil
		}
	}
	return u.String()
}

func (s *Service) chatDir(chat string) (string, error) {
	if !idPattern.MatchString(chat) {
		return "", refusedf("bad chat id")
	}
	return filepath.Join(s.Dir, "remote", "out", chat), nil
}

// shadow is our repository for the chat's folder. It borrows the project's
// objects and writes its own beside them.
func (s *Service) shadow(ctx context.Context, chat string, p project) (workTree, error) {
	dir, err := s.chatDir(chat)
	if err != nil {
		return workTree{}, err
	}
	w := workTree{gitDir: filepath.Join(dir, shortHash(p.top)+".git"), dir: p.top, crlf: p.crlf}
	w.index = filepath.Join(w.gitDir, "console-index")
	if err := w.init(ctx); err != nil {
		return w, err
	}
	files := map[string]string{"info/exclude": p.exclude, "shallow": "", "objects/info/alternates": ""}
	if p.objects != "" {
		files["objects/info/alternates"] = filepath.ToSlash(p.objects) + "\n"
	}
	if len(p.shallow) > 0 {
		files["shallow"] = strings.Join(p.shallow, "\n") + "\n"
	}
	for name, text := range files {
		path := filepath.Join(w.gitDir, filepath.FromSlash(name))
		if text == "" {
			if err := os.Remove(path); err != nil && !errors.Is(err, os.ErrNotExist) {
				return w, err
			}
			continue
		}
		if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
			return w, err
		}
		if err := os.WriteFile(path, []byte(text), 0o600); err != nil {
			return w, err
		}
	}
	return w, nil
}

func baseRef(peerID string) string { return "refs/console/base/" + peerID }

// SyncOptions are what the agent may ask for when code is sent.
type SyncOptions struct {
	// Large says that the user agreed to a very large transfer.
	Large bool
	// History also sends the project's older commits.
	History bool

	// seen hears how much has been sent.
	seen func(sent, total int64)
	// moving is set when the code goes along with its chat.
	moving *movingCode
}

// Sync sends what the other server lacks of the chat's folder, and does nothing
// when nothing changed. note says what was sent and how long that took.
func (s *Service) Sync(ctx context.Context, server, chat, cwd string, opts SyncOptions) (note string, err error) {
	peer, err := s.find(ctx, server)
	if err != nil {
		return "", err
	}
	p, err := s.inspect(ctx, cwd)
	l := s.linkFor(chat, peer)
	l.mu.Lock()
	defer l.mu.Unlock()
	name := cleanName(peer.Name)
	if errors.As(err, new(noProject)) {
		// Nothing to send, and still a server to work on.
		if l.tree == "none" {
			return "", nil
		}
		l.tree = "none"
		note = "This chat has no project folder, so nothing was sent: it works in an empty folder on " + name + "."
		s.tellAgent(l, note)
		return note, nil
	}
	if err != nil {
		return "", err
	}
	if opts.moving != nil {
		p.ref = opts.moving.ref
	}
	if err := s.remember(chat, peer); err != nil {
		return "", err
	}

	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	var state syncState
	var asked errgroup
	ask := func() error { return s.do(ctx, peer, chat, "syncState", p.ref, &state) }
	early := l.tree == "" || opts.History
	if early {
		// The other server may have to look at its own copy of the project
		// first, which it can do while this one reads the files here.
		asked.run(ask)
	}
	defer func() {
		cancel()
		_ = asked.wait()
	}()

	if err := p.load(ctx); err != nil {
		return "", err
	}
	w, tree, err := s.snapshotHere(ctx, chat, p)
	if err != nil {
		return "", err
	}
	same := l.tree == tree && l.head == p.head
	if same && !opts.History {
		return "", nil
	}
	if early {
		err = asked.wait()
	} else {
		err = ask()
	}
	if err != nil {
		return "", err
	}
	if !same {
		if note, err = s.sendCode(ctx, peer, l, chat, p, w, tree, &state, opts); err != nil {
			return "", err
		}
	}
	if opts.History {
		begun := time.Now()
		size, err := s.sendOlder(ctx, peer, chat, p, w, state.Cuts, opts)
		if err != nil {
			return "", err
		}
		if size > 0 {
			note = strings.TrimSpace(fmt.Sprintf("%s Sent the older history to %s (%s in %s), so git log, blame, merge and rebase see all of it there.", note, name, utils.HumanBytes(int(size)), seconds(time.Since(begun))))
		} else if note == "" {
			note = name + " already has all the history that is on this server."
		}
		state.Cuts = nil
	}
	s.mu.Lock()
	l.short = len(state.Cuts) > 0
	s.mu.Unlock()
	return note, nil
}

// tellAgent leaves a note for the agent's next step.
func (s *Service) tellAgent(l *link, note string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	l.note = note
}

func seconds(d time.Duration) string { return fmt.Sprintf("%.1f s", d.Seconds()) }

// sendCode sends the folder's files as they are in tree, with the commits under
// them. The caller holds the link's lock. state is updated to what the other
// server has afterwards.
func (s *Service) sendCode(ctx context.Context, peer cloudauth.Peer, l *link, chat string, p project, w workTree, tree string, state *syncState, opts SyncOptions) (note string, err error) {
	name := cleanName(peer.Name)
	knowsBase := state.Base != "" && w.has(ctx, state.Base)
	if knowsBase && state.Head == p.head {
		if at, err := w.treeOf(ctx, state.Base); err == nil && at == tree {
			l.tree, l.head = tree, p.head
			return "", nil
		}
	}
	begun := time.Now()
	parents := []string{p.head}
	if knowsBase {
		parents = append(parents, state.Base)
	}
	commit, err := w.commit(ctx, tree, parents...)
	if err != nil {
		return "", err
	}
	have, err := w.present(ctx, state.Have)
	if err != nil {
		return "", err
	}
	have = slices.DeleteFunc(have, func(id string) bool { return id == commit })
	if w, err = w.asSeenBy(peer.ID, p.shallow, state.Cuts); err != nil {
		return "", err
	}
	in := syncApply{Project: p.ref, Commit: commit, Head: p.head, Branch: p.branch, Shallow: p.shallow}
	if opts.moving != nil {
		in.Moving = p.main(ctx)
	}
	if !opts.History && !slices.Contains(have, p.head) {
		p.measure(ctx)
		cuts, err := p.recent(ctx, w, have)
		if err != nil {
			return "", err
		}
		if len(cuts) > 0 {
			state.Cuts = append(state.Cuts, cuts...)
			in.Shallow = append(slices.Clone(p.shallow), cuts...)
			if w, err = w.asSeenBy(peer.ID, p.shallow, state.Cuts); err != nil {
				return "", err
			}
		}
	}
	revs, err := w.revsFor(ctx, refSent, commit, have)
	if err != nil {
		return "", err
	}
	file, sha, size, err := w.bundleOnce(ctx, "send-", commit+strings.Join(have, ",")+strings.Join(state.Cuts, ","), revs)
	if err != nil {
		return "", err
	}
	if size > askAbove && !opts.Large {
		if opts.moving != nil {
			return "", &tooLarge{size}
		}
		return "", refusedf("sending this project to %s means a transfer of %s. Ask the user first; if they agree, call server(%q).sync({confirmLarge: true})", name, utils.HumanBytes(int(size)), name)
	}
	packed := time.Now()
	if err := s.upload(ctx, peer, file, sha, size, opts.seen); err != nil {
		return "", fmt.Errorf("sending the code to %s did not finish; the next call continues where it stopped: %w", name, err)
	}
	sent := time.Now()
	var applied syncApplied
	in.Sha = sha
	if p.sub != "." {
		in.Sub = filepath.ToSlash(p.sub)
	}
	if err := s.do(ctx, peer, chat, "syncApply", in, &applied); err != nil {
		return "", err
	}
	_ = os.Remove(file)
	if len(applied.Conflicts) > 0 {
		return "", refusedf("not run, and nothing was overwritten: these files changed both here and on %s: %s. Call server(%q).pull() to combine the changes in this chat's folder, settle any conflict markers there, then try again", name, strings.Join(applied.Conflicts, ", "), name)
	}
	if _, err := w.git(ctx, "update-ref", baseRef(peer.ID), commit); err != nil {
		return "", err
	}
	l.tree, l.head = tree, p.head
	took := fmt.Sprintf("%s in %s: %s to pack, %s to send, %s to unpack there", utils.HumanBytes(int(size)), seconds(time.Since(begun)),
		seconds(packed.Sub(begun)), seconds(sent.Sub(packed)), seconds(time.Since(sent)))
	if state.Base != "" {
		return fmt.Sprintf("Sent what changed to %s (%s).", name, took), nil
	}
	note = fmt.Sprintf("Sent the project to %s (%s). This chat works there in %s.", name, took, applied.Dir)
	if applied.Saved != "" {
		note += " It was also added to that server's Console as a project, in " + applied.Saved + "."
	}
	if len(state.Cuts) > 0 {
		note += " " + shortHistory(name)
	}
	s.tellAgent(l, note)
	return note, nil
}

func shortHistory(name string) string {
	return fmt.Sprintf("Git there has the recent commits only. Commits, pushes and pull requests work as usual, but git log and blame end early, and a merge or rebase onto something older fails. server(%q).sync({fullHistory: true}) sends the rest.", name)
}

// historyTrouble matches what git says when it misses older commits.
var historyTrouble = regexp.MustCompile(`(?i)unrelated histories|no merge base|shallow|bad revision|unknown revision|ambiguous argument`)

// HistoryHint explains a failed git command on a server that has only the
// recent commits, or returns "".
func (s *Service) HistoryHint(chat string, peer cloudauth.Peer, output string) string {
	l := s.linkFor(chat, peer)
	s.mu.Lock()
	short := l.short
	s.mu.Unlock()
	if !short || !historyTrouble.MatchString(output) {
		return ""
	}
	return shortHistory(cleanName(peer.Name))
}

func (s *Service) snapshotHere(ctx context.Context, chat string, p project) (workTree, string, error) {
	w, err := s.shadow(ctx, chat, p)
	if err != nil {
		return w, "", err
	}
	// One chat's folder has one index, whichever servers it is sent to.
	defer s.lockHub(w.gitDir)()
	tree, err := w.snapshot(ctx, p.force)
	return w, tree, err
}

// bundleOnce bundles what revs selects, or finds the bundle of an earlier try
// that was cut off, so that the transfer can go on with the same bytes. key
// names the content, and kind the bundles it replaces.
func (w workTree) bundleOnce(ctx context.Context, kind, key, revs string) (file, sha string, size int64, err error) {
	file = filepath.Join(w.gitDir, kind+shortHash(key)+".bundle")
	if _, err := os.Stat(file); err != nil {
		old, _ := filepath.Glob(filepath.Join(w.gitDir, kind+"*"))
		for _, path := range old {
			_ = os.Remove(path)
		}
		part := file + "." + randomID() + ".part"
		if err := w.bundle(ctx, part, revs); err != nil {
			_ = os.Remove(part)
			return "", "", 0, err
		}
		if err := os.Rename(part, file); err != nil {
			return "", "", 0, err
		}
	}
	sha, size, err = fileSha(file)
	return file, sha, size, err
}

// Incoming is what changed on another server, next to what is here.
type Incoming struct {
	Files     []string
	Conflicts []string
	Diff      string
	// Top is the folder Files are relative to.
	Top string

	w            workTree
	commit       string
	here, merged string
}

// changes fetches what changed on the other server and works out the result of
// combining it with this folder, without changing either. The caller holds the
// link's lock.
func (s *Service) changes(ctx context.Context, peer cloudauth.Peer, chat, cwd string, large bool) (*Incoming, error) {
	p, err := s.inspect(ctx, cwd)
	if err != nil {
		return nil, err
	}
	if err := p.load(ctx); err != nil {
		return nil, err
	}
	name := cleanName(peer.Name)
	var packed packedChanges
	if err := s.do(ctx, peer, chat, "changes", changesRequest{}, &packed); err != nil {
		return nil, err
	}
	out := &Incoming{Top: p.top}
	if packed.None {
		return out, nil
	}
	if !commitPattern.MatchString(packed.Commit) || !commitPattern.MatchString(packed.Base) || !shaPattern.MatchString(packed.Sha) {
		return nil, refusedf("%s: the answer could not be read", name)
	}
	if packed.Size > askAbove && !large {
		return nil, refusedf("the changes on %s are %s. Ask the user first; if they agree, pass {confirmLarge: true}", name, utils.HumanBytes(int(packed.Size)))
	}
	w, here, err := s.snapshotHere(ctx, chat, p)
	if err != nil {
		return nil, err
	}
	if !w.has(ctx, packed.Base) {
		return nil, refusedf("this server no longer has its record of what it sent to %s, so the changes can't be combined. Read the changed files there and write them here instead", name)
	}
	file := filepath.Join(w.gitDir, "recv-"+packed.Sha)
	if err := s.download(ctx, peer, file, packed.Sha, packed.Size); err != nil {
		return nil, err
	}
	defer os.Remove(file)
	if err := w.unbundle(ctx, file, refBack, "refs/console/in/"+peer.ID, packed.Commit); err != nil {
		return nil, err
	}
	out.w, out.commit, out.here = w, packed.Commit, here
	theirs, err := w.treeOf(ctx, packed.Commit)
	if err != nil {
		return nil, err
	}
	if out.merged, out.Conflicts, err = w.merge(ctx, packed.Base, here, theirs); err != nil {
		return nil, err
	}
	if out.Files, err = w.changedFiles(ctx, packed.Base, packed.Commit); err != nil {
		return nil, err
	}
	diff, err := w.git(ctx, "diff-tree", "-r", "-p", "--stat", "--no-renames", "--no-ext-diff", "--no-textconv", packed.Base, packed.Commit)
	if err != nil {
		return nil, err
	}
	if len(diff) > maxDiff {
		diff = clip(diff, maxDiff) + "\n[the rest of the diff is left out]"
	}
	out.Diff = diff
	return out, nil
}

// Changes shows what changed on the other server since code was last sent.
func (s *Service) Changes(ctx context.Context, server, chat, cwd string, large bool) (*Incoming, error) {
	peer, err := s.find(ctx, server)
	if err != nil {
		return nil, err
	}
	l := s.linkFor(chat, peer)
	l.mu.Lock()
	defer l.mu.Unlock()
	return s.changes(ctx, peer, chat, cwd, large)
}

// Pull brings the changes into the chat's folder. before is called with the
// full paths that are about to change.
func (s *Service) Pull(ctx context.Context, server, chat, cwd string, large bool, before func(paths []string)) (*Incoming, error) {
	peer, err := s.find(ctx, server)
	if err != nil {
		return nil, err
	}
	l := s.linkFor(chat, peer)
	l.mu.Lock()
	defer l.mu.Unlock()
	in, err := s.changes(ctx, peer, chat, cwd, large)
	if err != nil {
		return nil, err
	}
	if in.commit == "" {
		s.mu.Lock()
		l.changed = 0
		s.mu.Unlock()
		return in, nil
	}
	touched, err := in.w.changedFiles(ctx, in.here, in.merged)
	if err != nil {
		return nil, err
	}
	paths := make([]string, len(touched))
	for i, rel := range touched {
		paths[i] = filepath.Join(in.Top, filepath.FromSlash(rel))
	}
	if before != nil {
		before(paths)
	}
	defer s.lockHub(in.w.gitDir)()
	if err := in.w.checkout(ctx, in.here, in.merged); err != nil {
		return nil, fmt.Errorf("the changes were not applied: %w", err)
	}
	in.Files = touched
	if _, err := in.w.git(ctx, "update-ref", baseRef(peer.ID), in.commit); err != nil {
		return nil, err
	}
	l.tree, l.head = "", ""
	if err := s.do(ctx, peer, chat, "accepted", changesRequest{Commit: in.commit}, nil); err != nil {
		return nil, fmt.Errorf("the changes are in this chat's folder, but %w", err)
	}
	s.mu.Lock()
	l.changed = 0
	s.mu.Unlock()
	return in, nil
}

func (s *Service) usedPath(chat string) (string, error) {
	dir, err := s.chatDir(chat)
	return filepath.Join(dir, "servers.json"), err
}

// remember notes that the chat has used peer, so its folder there can be
// removed with the chat, also after a restart.
func (s *Service) remember(chat string, peer cloudauth.Peer) error {
	path, err := s.usedPath(chat)
	if err != nil {
		return err
	}
	s.applyMu.Lock()
	defer s.applyMu.Unlock()
	var used []string
	if _, err := readJSON(path, &used); err != nil {
		return err
	}
	if slices.Contains(used, peer.ID) {
		return nil
	}
	return utils.WriteJSON(path, append(used, peer.ID))
}

// Forget removes a deleted chat's folders here and on the servers it used.
func (s *Service) Forget(chat string) {
	s.forgetSessions(chat)
	s.unhost(chat)
	dir, err := s.chatDir(chat)
	if err != nil {
		return
	}
	var used []string
	if _, err := readJSON(filepath.Join(dir, "servers.json"), &used); err != nil {
		return
	}
	for _, p := range s.Peers() {
		if slices.Contains(used, p.ID) {
			s.tell(p, "forget", taskRef{Chat: chat})
		}
	}
	s.mu.Lock()
	for key := range s.links {
		if strings.HasPrefix(key, chat+"/") {
			delete(s.links, key)
		}
	}
	for key := range s.jobs {
		if strings.HasPrefix(key, chat+"/") {
			delete(s.jobs, key)
		}
	}
	s.mu.Unlock()
	s.closeForwards(func(f *Forward) bool { return f.chat == chat })
	s.switches.Delete(chat)
	_ = os.RemoveAll(dir)
}
