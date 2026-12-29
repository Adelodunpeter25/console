package remote

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// The target's side of moving code. A chat of another server works in its own
// folder: a checkout of the commit its project is at, with the uncommitted
// changes and .env files on top. The objects live in one hub repository per
// project, which also remembers what the chat's server sent last (base).

const (
	refSent = "refs/console/snap"
	refBack = "refs/console/back"
)

// projectRef names a project so that both servers mean the same one.
type projectRef struct {
	// Key is shared by every copy of a repository with a remote; without one
	// it is unique to the sending server and folder.
	Key    string `json:"key"`
	Shared bool   `json:"shared"`
	Name   string `json:"name"`
	// Yours says that Key was made by the server this is sent to.
	Yours bool `json:"yours,omitempty"`
	// URL is the origin remote without any credentials.
	URL string `json:"url,omitempty"`
	Git bool   `json:"git"`
}

type syncState struct {
	// Have lists commits this server already holds.
	Have []string `json:"have"`
	// Base is what the chat's server sent last, and Head the commit under it.
	Base string `json:"base,omitempty"`
	Head string `json:"head,omitempty"`
	// Cuts are the commits before which this server has no history.
	Cuts []string `json:"cuts,omitempty"`
}

type syncApply struct {
	Project projectRef `json:"project"`
	Sha     string     `json:"sha"`
	Commit  string     `json:"commit"`
	Head    string     `json:"head,omitempty"`
	Branch  string     `json:"branch,omitempty"`
	Sub     string     `json:"sub,omitempty"`
	// Shallow lists the commits that arrive without the history before them.
	Shallow []string `json:"shallow,omitempty"`
	// Moving is set when the chat itself comes along. Its folder is made later,
	// so the files are not written now, and a project that is new here is put on
	// this branch, which leaves the chat's own branch free.
	Moving *branchAt `json:"moving,omitempty"`
}

type branchAt struct {
	Name   string `json:"name,omitempty"`
	Commit string `json:"commit,omitempty"`
}

type syncApplied struct {
	Dir string `json:"dir"`
	// Conflicts are files changed on both sides; nothing was changed then.
	Conflicts []string `json:"conflicts,omitempty"`
	// Saved is where the project was added to this server's Console, if it was.
	Saved string `json:"saved,omitempty"`
}

type changesRequest struct {
	Commit string `json:"commit,omitempty"`
}

type packedChanges struct {
	None   bool   `json:"none,omitempty"`
	Commit string `json:"commit,omitempty"`
	Base   string `json:"base,omitempty"`
	Sha    string `json:"sha,omitempty"`
	Size   int64  `json:"size,omitempty"`
}

// workspace is what is remembered about one guest chat's folder.
type workspace struct {
	Name    string `json:"name"`
	Dir     string `json:"dir"`
	Sub     string `json:"sub,omitempty"`
	Hub     string `json:"hub"`
	Git     bool   `json:"git"`
	Base    string `json:"base,omitempty"`
	Head    string `json:"head,omitempty"`
	Branch  string `json:"branch,omitempty"`
	Offered string `json:"offered,omitempty"`
}

func (s *Service) workspacePath(owner string) string {
	return filepath.Join(s.Dir, "remote", "guests", owner+".json")
}

func (s *Service) loadWorkspace(owner string) (workspace, bool, error) {
	var ws workspace
	ok, err := readJSON(s.workspacePath(owner), &ws)
	return ws, ok, err
}

// lockWorkspace loads the state while nothing else changes it. A chat that has
// no folder here gets an empty one.
func (s *Service) lockWorkspace(owner string) (ws workspace, unlock func(), err error) {
	ws, ok, err := s.loadWorkspace(owner)
	if err != nil || !ok {
		return ws, func() {}, err
	}
	unlock = s.lockHub(ws.Hub)
	if ws, _, err = s.loadWorkspace(owner); err != nil {
		unlock()
	}
	return ws, unlock, err
}

func (ws workspace) tree(s *Service, owner string) workTree {
	return workTree{gitDir: ws.Hub, dir: ws.Dir, index: filepath.Join(s.Dir, "remote", "guests", owner+".index")}
}

// workspaceDir is where a guest chat's commands run, if its code is here.
func (s *Service) workspaceDir(owner string) (dir string, synced bool) {
	ws, ok, err := s.loadWorkspace(owner)
	if err != nil || !ok || ws.Base == "" {
		return "", false
	}
	if dir = filepath.Join(ws.Dir, ws.Sub); isDir(dir) {
		return dir, true
	}
	return ws.Dir, isDir(ws.Dir)
}

// scratchDir is where commands of a chat run that has sent no code.
func (s *Service) scratchDir(owner string) (string, error) {
	dir := filepath.Join(s.Workspaces, owner, "scratch")
	return dir, os.MkdirAll(dir, 0o700)
}

func isDir(path string) bool {
	info, err := os.Stat(path)
	return err == nil && info.IsDir()
}

func (s *Service) lockHub(hub string) func() {
	lock, _ := s.repos.LoadOrStore(hub, &sync.Mutex{})
	lock.(*sync.Mutex).Lock()
	return lock.(*sync.Mutex).Unlock
}

func (s *Service) hubPath(peerID string, ref projectRef) string {
	id := ref.Key
	if !ref.Shared {
		id = peerID + "/" + ref.Key
	}
	return filepath.Join(s.Workspaces, ".hubs", shortHash(id)+".git")
}

// openHub creates the project's hub on first use. When this Console already has
// the project, its commits are copied in, so only what is missing is sent.
func (s *Service) openHub(ctx context.Context, peerID string, ref projectRef) (workTree, error) {
	hub := workTree{gitDir: s.hubPath(peerID, ref)}
	if _, err := os.Stat(filepath.Join(hub.gitDir, "HEAD")); err == nil {
		return hub, nil
	}
	if err := hub.init(ctx); err != nil {
		return hub, err
	}
	if dir, ok := s.findProject(peerID, ref); ok && ref.Git {
		if _, err := hub.git(ctx, "fetch", "-q", "--no-tags", "--no-write-fetch-head", "--update-shallow", dir,
			"+refs/heads/*:refs/seed/heads/*", "+refs/remotes/origin/*:refs/seed/origin/*"); err != nil {
			slog.Info("remote: could not reuse the project already here", "dir", dir, "error", err)
		}
	}
	return hub, nil
}

func (s *Service) syncState(ctx context.Context, peer cloudauth.Peer, chat string, ref projectRef) (syncState, error) {
	defer s.lockHub(s.hubPath(peer.ID, ref))()
	hub, err := s.openHub(ctx, peer.ID, ref)
	if err != nil {
		return syncState{}, err
	}
	out := syncState{Have: []string{}, Cuts: hub.cuts()}
	refs, err := hub.git(ctx, "for-each-ref", "--sort=-committerdate", "--count=500", "--format=%(objecttype) %(objectname)")
	if err != nil {
		return out, err
	}
	seen := map[string]bool{}
	for line := range strings.SplitSeq(refs, "\n") {
		if id, ok := strings.CutPrefix(strings.TrimSpace(line), "commit "); ok && !seen[id] && len(out.Have) < 200 {
			seen[id] = true
			out.Have = append(out.Have, id)
		}
	}
	ws, ok, err := s.loadWorkspace(ownerOf(peer.ID, chat))
	if err != nil {
		return out, err
	}
	if ok && ws.Hub == hub.gitDir && isDir(ws.Dir) {
		out.Base, out.Head = ws.Base, ws.Head
	}
	return out, nil
}

// applySync brings the guest chat's folder to the state its own server has,
// keeping edits made here. When both changed the same lines nothing is touched.
func (s *Service) applySync(ctx context.Context, peer cloudauth.Peer, chat string, in syncApply) (syncApplied, error) {
	if !commitPattern.MatchString(in.Commit) || (in.Head != "" && !commitPattern.MatchString(in.Head)) ||
		(in.Sub != "" && !filepath.IsLocal(filepath.FromSlash(in.Sub))) {
		return syncApplied{}, refusedf("the request could not be read")
	}
	owner := ownerOf(peer.ID, chat)
	defer s.lockHub(s.hubPath(peer.ID, in.Project))()
	hub, err := s.openHub(ctx, peer.ID, in.Project)
	if err != nil {
		return syncApplied{}, err
	}
	inbox := s.inbox(peer.ID)
	file, err := inbox.verified(in.Sha)
	if err != nil {
		return syncApplied{}, err
	}
	if err := hub.addCuts(ctx, in.Shallow); err != nil {
		return syncApplied{}, err
	}
	refs := "refs/console/" + owner
	if err := hub.unbundle(ctx, file, refSent, refs+"/snap", in.Commit); err != nil {
		return syncApplied{}, err
	}
	_ = os.Remove(file)
	if in.Head != "" && !hub.has(ctx, in.Head) {
		return syncApplied{}, errors.New("the project's current commit did not arrive")
	}

	ws, known, err := s.loadWorkspace(owner)
	if err != nil {
		return syncApplied{}, err
	}
	if known && ws.Hub != hub.gitDir {
		return syncApplied{}, refusedf("this chat already works on another project (%s) on that server", ws.Name)
	}
	if !known || !isDir(ws.Dir) {
		name := safeName(in.Project.Name)
		ws = workspace{Name: name, Dir: filepath.Join(s.Workspaces, owner, name), Hub: hub.gitDir, Git: in.Project.Git}
		// Left by a first transfer that did not finish; nothing worked in it.
		_ = os.Remove(ws.tree(s, owner).index)
		if err := os.RemoveAll(ws.Dir); err != nil {
			return syncApplied{}, err
		}
		if err := os.MkdirAll(ws.Dir, 0o700); err != nil {
			return syncApplied{}, err
		}
		if err := os.MkdirAll(filepath.Dir(s.workspacePath(owner)), 0o700); err != nil {
			return syncApplied{}, err
		}
	}
	tree := ws.tree(s, owner)
	incoming, err := tree.treeOf(ctx, in.Commit)
	if err != nil {
		return syncApplied{}, err
	}
	if in.Moving != nil {
		ws.Git = false // nothing to keep up to date here
	} else if ws.Base == "" {
		if _, err := tree.git(ctx, "read-tree", "--reset", "-u", incoming); err != nil {
			return syncApplied{}, err
		}
	} else {
		here, err := tree.snapshot(ctx, nil)
		if err != nil {
			return syncApplied{}, err
		}
		merged, conflicts, err := tree.merge(ctx, ws.Base, here, incoming)
		if err != nil {
			return syncApplied{}, err
		}
		if len(conflicts) > 0 {
			return syncApplied{Dir: ws.Dir, Conflicts: conflicts}, nil
		}
		if err := tree.checkout(ctx, here, merged); err != nil {
			return syncApplied{}, err
		}
	}
	if _, err := hub.git(ctx, "update-ref", refs+"/base", in.Commit); err != nil {
		return syncApplied{}, err
	}
	if in.Head != "" {
		if _, err := hub.git(ctx, "update-ref", refs+"/head", in.Head); err != nil {
			return syncApplied{}, err
		}
	}
	// A failure here leaves the files right and only their git history behind.
	if ws.Git && in.Head != "" && (in.Head != ws.Head || in.Branch != ws.Branch) {
		if err := ws.follow(ctx, in); err != nil {
			slog.Warn("remote: could not update the folder's git history", "dir", ws.Dir, "error", err)
		}
	}
	ws.Base, ws.Head, ws.Branch, ws.Sub = in.Commit, in.Head, in.Branch, filepath.FromSlash(in.Sub)
	if err := utils.WriteJSON(s.workspacePath(owner), ws); err != nil {
		return syncApplied{}, err
	}
	out := syncApplied{Dir: filepath.Join(ws.Dir, ws.Sub)}
	if out.Saved, err = s.keepProject(ctx, peer.ID, hub, in, refs); err != nil {
		slog.Warn("remote: could not keep the project on this server", "name", in.Project.Name, "error", err)
	}
	return out, nil
}

// follow gives the folder a git repository of its own, on the project's branch
// and commit, so that git status there shows the same uncommitted changes. A
// commit the agent made there is left where it is.
func (ws workspace) follow(ctx context.Context, in syncApply) error {
	repo := workTree{gitDir: filepath.Join(ws.Dir, ".git"), dir: ws.Dir}
	if ws.Head == "" {
		if _, err := runGit(ctx, ws.Dir, gitEnv(""), nil, "init", "-q", "--template=", ws.Dir); err != nil {
			return err
		}
		if in.Project.URL != "" {
			if _, err := repo.git(ctx, "remote", "add", "origin", "--", in.Project.URL); err != nil {
				return err
			}
		}
	} else if at, err := repo.git(ctx, "rev-parse", "--verify", "-q", "HEAD"); err != nil || strings.TrimSpace(at) != ws.Head {
		return nil
	}
	info := filepath.Join(repo.gitDir, "objects", "info")
	if err := os.MkdirAll(info, 0o755); err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(info, "alternates"), []byte(filepath.ToSlash(filepath.Join(ws.Hub, "objects"))+"\n"), 0o644); err != nil {
		return err
	}
	// The folder may have fetched older history by itself since.
	if err := repo.addCuts(ctx, workTree{gitDir: ws.Hub}.cuts()); err != nil {
		return err
	}
	if ref := branchRef(ctx, repo, in.Branch); ref != "" {
		if _, err := repo.git(ctx, "symbolic-ref", "HEAD", ref); err != nil {
			return err
		}
		if _, err := repo.git(ctx, "update-ref", ref, in.Head); err != nil {
			return err
		}
	} else if _, err := repo.git(ctx, "update-ref", "--no-deref", "HEAD", in.Head); err != nil {
		return err
	}
	if _, err := repo.git(ctx, "read-tree", in.Head); err != nil {
		return err
	}
	_, _ = repo.git(ctx, "update-index", "-q", "--refresh")
	return nil
}

// branchRef is the full ref for a branch name, or "" when there is none or it
// is not a valid name.
func branchRef(ctx context.Context, repo workTree, branch string) string {
	if branch == "" || strings.HasPrefix(branch, "-") {
		return ""
	}
	if _, err := repo.git(ctx, "check-ref-format", "refs/heads/"+branch); err != nil {
		return ""
	}
	return "refs/heads/" + branch
}

// packChanges bundles what changed in the guest chat's folder since its server
// last sent code.
func (s *Service) packChanges(ctx context.Context, peer cloudauth.Peer, chat string, _ changesRequest) (packedChanges, error) {
	owner := ownerOf(peer.ID, chat)
	ws, unlock, err := s.lockWorkspace(owner)
	if err != nil {
		return packedChanges{}, err
	}
	defer unlock()
	if ws.Base == "" {
		return packedChanges{None: true}, nil
	}
	tree := ws.tree(s, owner)
	here, err := tree.snapshot(ctx, nil)
	if err != nil {
		return packedChanges{}, err
	}
	base, err := tree.treeOf(ctx, ws.Base)
	if err != nil {
		return packedChanges{}, err
	}
	if here == base {
		return packedChanges{None: true}, nil
	}
	commit, err := tree.commit(ctx, here, ws.Base)
	if err != nil {
		return packedChanges{}, err
	}
	box := s.outbox(peer.ID)
	if err := os.MkdirAll(box.dir, 0o700); err != nil {
		return packedChanges{}, err
	}
	file := filepath.Join(box.dir, randomID()+".tmp")
	defer os.Remove(file)
	revs, err := tree.revsFor(ctx, refBack, commit, []string{ws.Base})
	if err != nil {
		return packedChanges{}, err
	}
	if err := tree.bundle(ctx, file, revs); err != nil {
		return packedChanges{}, err
	}
	out := packedChanges{Commit: commit, Base: ws.Base}
	if out.Sha, out.Size, err = box.adopt(file); err != nil {
		return packedChanges{}, err
	}
	ws.Offered = commit
	return out, utils.WriteJSON(s.workspacePath(owner), ws)
}

// changesAccepted records that the chat's own folder now holds these changes.
func (s *Service) changesAccepted(ctx context.Context, peer cloudauth.Peer, chat, commit string) error {
	owner := ownerOf(peer.ID, chat)
	ws, unlock, err := s.lockWorkspace(owner)
	if err != nil {
		return err
	}
	defer unlock()
	switch commit {
	case "":
		return refusedf("the request could not be read")
	case ws.Base:
		return nil // a repeated request
	case ws.Offered:
	default:
		return refusedf("those changes are not the ones that server offered")
	}
	if _, err := ws.tree(s, owner).git(ctx, "update-ref", "refs/console/"+owner+"/base", commit); err != nil {
		return err
	}
	ws.Base, ws.Offered = commit, ""
	return utils.WriteJSON(s.workspacePath(owner), ws)
}

func (s *Service) countChanged(ctx context.Context, owner string) (int, error) {
	ws, unlock, err := s.lockWorkspace(owner)
	if err != nil {
		return 0, err
	}
	defer unlock()
	if ws.Base == "" {
		return 0, nil
	}
	tree := ws.tree(s, owner)
	here, err := tree.snapshot(ctx, nil)
	if err != nil {
		return 0, err
	}
	files, err := tree.changedFiles(ctx, ws.Base, here)
	return len(files), err
}

func (s *Service) removeWorkspace(owner string) error {
	ws, unlock, err := s.lockWorkspace(owner)
	if err != nil {
		return err
	}
	defer unlock()
	if ws.Hub != "" {
		tree := ws.tree(s, owner)
		for _, name := range []string{"snap", "base", "head"} {
			_, _ = workTree{gitDir: ws.Hub}.git(context.Background(), "update-ref", "-d", "refs/console/"+owner+"/"+name)
		}
		_ = os.Remove(tree.index)
	}
	if err := os.RemoveAll(filepath.Join(s.Workspaces, owner)); err != nil {
		return err
	}
	if err := os.Remove(s.workspacePath(owner)); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	return nil
}

// kept is a project that arrived from another server.
type kept struct {
	Dir string `json:"dir"`
	// Head is the commit Console last put there.
	Head string `json:"head,omitempty"`
}

func (s *Service) keptPath() string { return filepath.Join(s.Dir, "remote", "projects.json") }

func keptKey(peerID string, ref projectRef) string {
	if ref.Shared {
		return ref.Key
	}
	return peerID + "/" + ref.Key
}

// findProject looks for the project among this Console's own.
func (s *Service) findProject(peerID string, ref projectRef) (string, bool) {
	if (ref.Shared || ref.Yours) && s.ListProjects != nil {
		if list, err := s.ListProjects(); err == nil {
			for _, p := range list {
				if p.Key == ref.Key && isDir(p.Path) {
					return p.Path, true
				}
			}
		}
	}
	all := map[string]kept{}
	if _, err := readJSON(s.keptPath(), &all); err != nil {
		return "", false
	}
	k, ok := all[keptKey(peerID, ref)]
	return k.Dir, ok && isDir(k.Dir)
}

// keepProject saves a project that is new here among Console's projects, and
// moves one that Console saved earlier forward while nobody has edited it. A
// project the user added is never touched. A git project gets commits only: its
// uncommitted changes and .env files stay in the chat's own folder.
func (s *Service) keepProject(ctx context.Context, peerID string, hub workTree, in syncApply, refs string) (string, error) {
	s.applyMu.Lock()
	defer s.applyMu.Unlock()
	all := map[string]kept{}
	if _, err := readJSON(s.keptPath(), &all); err != nil {
		return "", err
	}
	key := keptKey(peerID, in.Project)
	mine, saved := all[key]
	if saved && !isDir(mine.Dir) {
		return "", nil // the user removed it; it does not come back
	}
	if _, exists := s.findProject(peerID, in.Project); exists && !saved {
		return "", nil
	}
	fetchHead := func(repo workTree) error {
		_, err := repo.git(ctx, "fetch", "-q", "--no-tags", "--update-shallow", hub.gitDir, refs+"/head")
		return err
	}
	if saved {
		if in.Moving != nil || !in.Project.Git || in.Head == "" || in.Head == mine.Head {
			return "", nil
		}
		repo := workTree{gitDir: filepath.Join(mine.Dir, ".git"), dir: mine.Dir}
		at, err := repo.git(ctx, "rev-parse", "--verify", "-q", "HEAD")
		if err != nil || strings.TrimSpace(at) != mine.Head {
			return "", nil
		}
		if dirty, err := repo.git(ctx, "status", "--porcelain"); err != nil || strings.TrimSpace(dirty) != "" {
			return "", err
		}
		if err := fetchHead(repo); err != nil {
			return "", err
		}
		if _, err := repo.git(ctx, "merge", "-q", "--ff-only", in.Head); err != nil {
			return "", nil // the branch moved sideways; leave it where it is
		}
		mine.Head = in.Head
		all[key] = mine
		return "", utils.WriteJSON(s.keptPath(), all)
	}

	dir, err := freeDir(s.Projects, safeName(in.Project.Name))
	if err != nil {
		return "", err
	}
	repo := workTree{gitDir: filepath.Join(dir, ".git"), dir: dir}
	fill := func() error {
		if !in.Project.Git || in.Head == "" {
			files := workTree{gitDir: hub.gitDir, dir: dir, index: filepath.Join(s.Dir, "remote", randomID()+".index")}
			defer os.Remove(files.index)
			_, err := files.git(ctx, "read-tree", "--reset", "-u", in.Commit)
			return err
		}
		if _, err := runGit(ctx, dir, gitEnv(""), nil, "init", "-q", "--template=", dir); err != nil {
			return err
		}
		if err := fetchHead(repo); err != nil {
			return err
		}
		if in.Project.URL != "" {
			if _, err := repo.git(ctx, "remote", "add", "origin", "--", in.Project.URL); err != nil {
				return err
			}
		}
		at := branchAt{in.Branch, in.Head}
		if in.Moving != nil {
			if at = *in.Moving; !repo.has(ctx, at.Commit) {
				at.Commit = in.Head
			}
		}
		if ref := branchRef(ctx, repo, at.Name); ref != "" {
			if _, err := repo.git(ctx, "symbolic-ref", "HEAD", ref); err != nil {
				return err
			}
		} else if in.Moving != nil {
			if _, err := repo.git(ctx, "update-ref", "--no-deref", "HEAD", at.Commit); err != nil {
				return err
			}
		}
		_, err := repo.git(ctx, "reset", "-q", "--hard", at.Commit)
		return err
	}
	if err := fill(); err != nil {
		_ = os.RemoveAll(dir)
		return "", err
	}
	if s.AddProject != nil {
		if err := s.AddProject(dir, filepath.Base(dir)); err != nil {
			_ = os.RemoveAll(dir)
			return "", err
		}
	}
	all[key] = kept{Dir: dir}
	// One that came with a chat is on another branch than the code sent later,
	// so it is not moved forward.
	if in.Moving == nil {
		all[key] = kept{Dir: dir, Head: in.Head}
	}
	return dir, utils.WriteJSON(s.keptPath(), all)
}

// freeDir creates a new folder under root, adding a number if the name is taken.
func freeDir(root, name string) (string, error) {
	if err := os.MkdirAll(root, 0o755); err != nil {
		return "", err
	}
	for i := 1; i < 100; i++ {
		dir := filepath.Join(root, name)
		if i > 1 {
			dir = fmt.Sprintf("%s-%d", dir, i)
		}
		err := os.Mkdir(dir, 0o755)
		if err == nil {
			return dir, nil
		}
		if !errors.Is(err, os.ErrExist) {
			return "", err
		}
	}
	return "", fmt.Errorf("%s already holds too many folders named %s", root, name)
}

// safeName turns a project name from another server into one folder name.
func safeName(name string) string {
	name = strings.Map(func(r rune) rune {
		if r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' || r == '.' || r == '_' || r == '-' {
			return r
		}
		return '-'
	}, name)
	name = strings.Trim(name, ".-")
	if len(name) > 60 {
		name = name[:60]
	}
	if name == "" || strings.EqualFold(name, "scratch") {
		return "project"
	}
	return name
}
