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
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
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
	config := func(name string) string {
		out, _ := projectGit(ctx, p.top, "config", "--get", name)
		return out
	}
	if config("core.sparseCheckout") == "true" {
		return refusedf("this project uses a sparse checkout, which can't be sent to another server yet")
	}
	if out, _ := projectGit(ctx, p.top, "config", "--get-regexp", `^remote\..*\.promisor$`); out != "" {
		return refusedf("this project is a partial clone, so its history is not all here to send. Run 'git fetch --refetch' without a filter, or clone it in full")
	}
	if err := p.refuseLFS(ctx); err != nil {
		return err
	}
	p.crlf = config("core.autocrlf")
	if !slices.Contains([]string{"true", "input", "false"}, p.crlf) {
		p.crlf = "false"
	}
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
	var err error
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
	// Files that are tracked although a rule ignores them.
	tracked, err := projectGit(ctx, p.top, "ls-files", "-z", "--cached", "--ignored", "--exclude-standard")
	if err != nil {
		return err
	}
	for name := range strings.SplitSeq(tracked, "\x00") {
		if name != "" {
			p.force = append(p.force, name)
		}
	}
	local, err := gitsvc.CopiedIgnoredFiles(ctx, p.top)
	if err != nil {
		return err
	}
	p.force = append(p.force, local...)
	return nil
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

// Sync sends what the other server lacks of the chat's folder. It does nothing
// when nothing changed. large says the user agreed to a very large transfer.
func (s *Service) Sync(ctx context.Context, server, chat, cwd string, large bool) (note string, err error) {
	peer, err := s.find(ctx, server)
	if err != nil {
		return "", err
	}
	p, err := s.inspect(ctx, cwd)
	l := s.linkFor(chat, peer)
	l.mu.Lock()
	defer l.mu.Unlock()
	defer func() {
		if note != "" {
			s.mu.Lock()
			l.note = note
			s.mu.Unlock()
		}
	}()
	if errors.As(err, new(noProject)) {
		// Nothing to send, and still a server to work on.
		if l.tree == "none" {
			return "", nil
		}
		l.tree = "none"
		return "This chat has no project folder, so nothing was sent: it works in an empty folder on " + cleanName(peer.Name) + ".", nil
	}
	if err != nil {
		return "", err
	}
	if err := s.remember(chat, peer); err != nil {
		return "", err
	}
	if err := p.load(ctx); err != nil {
		return "", err
	}
	w, tree, err := s.snapshotHere(ctx, chat, p)
	if err != nil {
		return "", err
	}
	if l.tree == tree && l.head == p.head {
		return "", nil
	}
	name := cleanName(peer.Name)
	var state syncState
	if err := s.do(ctx, peer, chat, "syncState", p.ref, &state); err != nil {
		return "", err
	}
	knowsBase := state.Base != "" && w.has(ctx, state.Base)
	if knowsBase && state.Head == p.head {
		if at, err := w.treeOf(ctx, state.Base); err == nil && at == tree {
			l.tree, l.head = tree, p.head
			return "", nil
		}
	}
	parents := []string{p.head}
	if knowsBase {
		parents = append(parents, state.Base)
	}
	commit, err := w.commit(ctx, tree, parents...)
	if err != nil {
		return "", err
	}
	var have []string
	for _, id := range state.Have {
		if id != commit && w.has(ctx, id) {
			have = append(have, id)
		}
	}
	file, sha, size, err := w.packed(ctx, commit, have)
	if err != nil {
		return "", err
	}
	if size > askAbove && !large {
		return "", refusedf("sending this project to %s means a transfer of %s. Ask the user first; if they agree, call server(%q).sync({confirmLarge: true})", name, utils.HumanBytes(int(size)), name)
	}
	if err := s.upload(ctx, peer, file, sha, size); err != nil {
		return "", fmt.Errorf("sending the code to %s did not finish; the next call continues where it stopped: %w", name, err)
	}
	var applied syncApplied
	in := syncApply{Project: p.ref, Sha: sha, Commit: commit, Head: p.head, Branch: p.branch, Shallow: p.shallow}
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
	first := state.Base == ""
	l.tree, l.head = tree, p.head
	if first {
		note = fmt.Sprintf("Sent the project to %s (%s). This chat works there in %s.", name, utils.HumanBytes(int(size)), applied.Dir)
		if applied.Saved != "" {
			note += " It was also added to that server's Console as a project, in " + applied.Saved + "."
		}
	}
	return note, nil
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

// packed bundles commit, or finds the bundle of an earlier try that was cut
// off, so that the transfer can go on with the same bytes.
func (w workTree) packed(ctx context.Context, commit string, have []string) (file, sha string, size int64, err error) {
	file = filepath.Join(w.gitDir, "send-"+shortHash(commit+strings.Join(have, ","))+".bundle")
	if _, err := os.Stat(file); err != nil {
		old, _ := filepath.Glob(filepath.Join(w.gitDir, "send-*"))
		for _, path := range old {
			_ = os.Remove(path)
		}
		part := file + "." + randomID() + ".part"
		if err := w.bundle(ctx, part, refSent, commit, have); err != nil {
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
