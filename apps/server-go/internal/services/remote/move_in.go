package remote

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Moving a chat, seen from the server it goes to. Until it is activated the
// copy is a folder, a worktree and a record of both, and no list shows it.

// heldFor is how long a copy is kept for a server that never came back to it.
const heldFor = 7 * 24 * time.Hour

// Arrival is a chat that came from another server and is not in use yet.
type Arrival struct {
	Chat string `json:"chat"`
	// Dir holds what the chat's own server packed.
	Dir  string `json:"dir"`
	From Origin `json:"from"`
	// Cwd is the chat's folder here, and OldCwd the one it had there.
	Cwd     string `json:"cwd"`
	OldCwd  string `json:"oldCwd"`
	Scratch bool   `json:"scratch,omitempty"`
	// Project is the project's folder. New says that it came with the chat, so
	// Console does not know it yet.
	Project string `json:"project,omitempty"`
	New     bool   `json:"new,omitempty"`
	// ProjectID is set by Prepare, for a project that is only added later too.
	ProjectID string    `json:"projectId,omitempty"`
	Tree      *Worktree `json:"tree,omitempty"`

	Provider string `json:"provider"`
	Model    string `json:"model"`
	// Note tells the agent what is different here.
	Note string `json:"note"`

	Since time.Time `json:"since"`
	// Archive is the file that Dir came from.
	Archive string `json:"archive"`
	// Made is a folder to remove when the chat does not come after all.
	Made string `json:"made,omitempty"`
}

// Worktree is the git worktree made for a chat.
type Worktree struct {
	Path   string `json:"path"`
	Branch string `json:"branch"`
	// Repo is the project's folder, and GitDir its repository.
	Repo   string `json:"repo"`
	GitDir string `json:"gitDir"`
	// Was is the commit the branch was at, when it was here already.
	Was  string `json:"was,omitempty"`
	Head string `json:"head"`
}

func (s *Service) heldDir(owner string) string {
	return filepath.Join(s.Dir, "remote", "moves", "in", owner)
}

func (s *Service) loadHeld(owner string) (*Arrival, error) {
	var a Arrival
	ok, err := readJSON(s.heldDir(owner)+".json", &a)
	if err != nil || !ok {
		return nil, err
	}
	return &a, nil
}

func (s *Service) saveHeld(owner string, a *Arrival) error {
	return utils.WriteJSON(s.heldDir(owner)+".json", a)
}

func (s *Service) moveCheck(ctx context.Context, peer cloudauth.Peer, in moveQuestion) (MoveOptions, error) {
	out := MoveOptions{}
	out.Providers, out.ModelAvailable = s.Chats.Providers(ctx, in.Provider, in.Model)
	if out.Providers == nil {
		out.Providers = []Provider{}
	}
	if in.Project.Name != "" {
		_, out.HasProject = s.findProject(peer.ID, in.Project)
	}
	return out, nil
}

// movePrepare unpacks a chat and makes the folder it will work in.
func (s *Service) movePrepare(ctx context.Context, peer cloudauth.Peer, chat string, in arriving) error {
	owner := ownerOf(peer.ID, chat)
	defer s.lockHub(s.heldDir(owner))()
	if there, err := s.Chats.About(chat); err != nil || there != nil {
		return errors.Join(err, refusedf("this chat is in use on that server already"))
	}
	archive, err := s.inbox(peer.ID).verified(in.Sha)
	if err != nil {
		return err
	}
	// Left by an earlier try.
	if err := s.discard(owner); err != nil {
		return err
	}
	a := &Arrival{
		Chat: chat, Dir: s.heldDir(owner), Archive: archive, OldCwd: in.Cwd, Scratch: in.Scratch, Provider: in.Provider, Model: in.Model, Since: time.Now(),
		From: Origin{ServerID: peer.ID, ServerName: cleanName(peer.Name), ChatID: in.From, At: time.Now().UnixMilli()},
	}
	if err := s.saveHeld(owner, a); err != nil {
		return err
	}
	if err := s.unpackChat(ctx, peer, owner, archive, in, a); err != nil {
		_ = removeFile(archive)
		if undo := s.discard(owner); undo != nil {
			slog.Warn("remote: could not remove a chat that did not arrive", "chat", chat, "error", undo)
		}
		return err
	}
	return nil
}

func (s *Service) unpackChat(ctx context.Context, peer cloudauth.Peer, owner, archive string, in arriving, a *Arrival) error {
	into := map[string]string{"chat": a.Dir}
	if in.Code == codeFiles || in.Scratch {
		if in.Scratch {
			a.Made = filepath.Join(s.Dir, "scratch", a.Chat)
			if err := os.MkdirAll(a.Made, 0o755); err != nil {
				return err
			}
		} else {
			dir, err := freeDir(s.Projects, safeName(in.Project.Name))
			if err != nil {
				return err
			}
			a.Made, a.Project, a.New = dir, dir, true
		}
		a.Cwd, into["files"] = a.Made, a.Made
		if err := s.saveHeld(owner, a); err != nil {
			return err
		}
	}
	if err := readArchive(ctx, archive, into); err != nil {
		return err
	}
	var extra []string
	if in.Code == codeGit {
		var err error
		if extra, err = s.placeCode(ctx, peer, owner, in, a); err != nil {
			return err
		}
	}
	a.Note = a.describe(extra)
	if err := s.Chats.Prepare(ctx, a); err != nil {
		return err
	}
	return s.saveHeld(owner, a)
}

func (a *Arrival) describe(extra []string) string {
	lines := []string{fmt.Sprintf("# This chat was moved\nIt began on the user's server %q and continues on this one. All later work happens here.", a.From.ServerName)}
	if a.OldCwd != "" && a.Cwd != "" {
		lines = append(lines, fmt.Sprintf("- Its folder was %s and is now %s. Earlier messages name files by the old path: look for them under the new one.", a.OldCwd, a.Cwd))
	}
	lines = append(lines, extra...)
	lines = append(lines, "- Ignored folders such as node_modules and build output did not come along, so install the dependencies before building or testing. Uncommitted changes and .env files did.",
		"- Terminals, browser tabs, forwarded ports, webhooks and sign-ins of MCP servers stayed on the old server.")
	return strings.Join(lines, "\n")
}

// placeCode gives the chat a worktree of the project, on its own branch and with
// its uncommitted changes. The project's own folder is not touched.
func (s *Service) placeCode(ctx context.Context, peer cloudauth.Peer, owner string, in arriving, a *Arrival) (notes []string, err error) {
	ws, ok, err := s.loadWorkspace(owner)
	if err != nil {
		return nil, err
	}
	if !ok || ws.Base == "" || ws.Head == "" || in.Sub != "" && !filepath.IsLocal(filepath.FromSlash(in.Sub)) {
		return nil, errors.New("the chat's code did not arrive")
	}
	dir, ok := s.findProject(peer.ID, in.Project)
	if !ok {
		return nil, fmt.Errorf("the project %s was removed from that server", in.Project.Name)
	}
	top, err := projectGit(ctx, dir, "rev-parse", "--show-toplevel")
	if err != nil {
		return nil, err
	}
	common, err := projectGit(ctx, dir, "rev-parse", "--git-common-dir")
	if err != nil {
		return nil, err
	}
	if common = filepath.FromSlash(common); !filepath.IsAbs(common) {
		common = filepath.Join(dir, common)
	}
	repo := workTree{gitDir: filepath.Clean(common)}
	defer s.lockHub(ws.Hub)()
	defer s.lockHub(repo.gitDir)()
	hub := workTree{gitDir: ws.Hub}

	// Where the project's history has a gap that the user's copy does not have,
	// git refuses this, and the gap is only accepted when there is no other way.
	arrived := "refs/console/moved/" + a.Chat
	fetch := []string{"fetch", "-q", "--no-tags", "--no-write-fetch-head", "--no-recurse-submodules", hub.gitDir, "+refs/console/" + owner + "/head:" + arrived}
	if _, err := repo.git(ctx, fetch...); err != nil || !repo.has(ctx, ws.Head) {
		if _, err := repo.git(ctx, append(fetch[:1:1], append([]string{"--update-shallow"}, fetch[1:]...)...)...); err != nil {
			return nil, err
		}
	}
	defer repo.git(context.WithoutCancel(ctx), "update-ref", "-d", arrived)

	tree := &Worktree{Repo: filepath.FromSlash(top), GitDir: repo.gitDir, Head: ws.Head}
	want := ws.Branch
	if in.New {
		want = utils.RandomCodename()
	}
	if err := s.pickBranch(ctx, repo, want, tree); err != nil {
		return nil, err
	}
	a.Tree, a.Project = tree, dir
	a.Cwd = filepath.Join(tree.Path, filepath.FromSlash(in.Sub))
	// Written down before it is made, so that it is removed whatever happens.
	if err := s.saveHeld(owner, a); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(filepath.Dir(tree.Path), 0o755); err != nil {
		return nil, err
	}
	if _, err := repo.git(ctx, "update-ref", "refs/heads/"+tree.Branch, ws.Head, tree.Was); err != nil {
		return nil, err
	}
	if _, err := repo.git(ctx, "worktree", "add", "-q", "--no-checkout", tree.Path, tree.Branch); err != nil {
		return nil, err
	}
	files := workTree{gitDir: ws.Hub, dir: tree.Path, index: filepath.Join(a.Dir, "index")}
	defer os.Remove(files.index)
	if _, err := files.git(ctx, "read-tree", "--reset", "-u", ws.Base); err != nil {
		return nil, err
	}
	own := func(args ...string) error {
		_, err := runGit(ctx, tree.Path, gitEnv(""), nil, append([]string{"-c", "core.hooksPath=" + os.DevNull}, args...)...)
		return err
	}
	if err := own("read-tree", "HEAD"); err != nil {
		return nil, err
	}
	_ = own("update-index", "-q", "--refresh")
	if err := os.MkdirAll(a.Cwd, 0o755); err != nil {
		return nil, err
	}

	if in.Upstream != "" && branchRef(ctx, repo, in.Upstream) != "" {
		tracking := "refs/remotes/origin/" + in.Upstream
		if _, err := repo.git(ctx, "rev-parse", "--verify", "-q", tracking); err != nil && repo.has(ctx, in.UpstreamAt) {
			_, _ = repo.git(ctx, "update-ref", tracking, in.UpstreamAt)
		}
		_, _ = repo.git(ctx, "config", "branch."+tree.Branch+".remote", "origin")
		_, _ = repo.git(ctx, "config", "branch."+tree.Branch+".merge", "refs/heads/"+in.Upstream)
	}
	if tree.Branch != ws.Branch {
		was := ws.Branch
		if in.New && was != "" {
			notes = append(notes, fmt.Sprintf("- It works in a git worktree of %s, on the new branch %s, which starts from %s with that chat's uncommitted changes.", dir, tree.Branch, was))
		} else if was == "" {
			notes = append(notes, fmt.Sprintf("- It works in a git worktree of %s, on the new branch %s (there was no branch before).", dir, tree.Branch))
		} else {
			notes = append(notes, fmt.Sprintf("- It works in a git worktree of %s. The branch %s is taken there, so this one is called %s. To push to the same branch as before: git push origin HEAD:%s", dir, was, tree.Branch, was))
		}
	} else {
		notes = append(notes, fmt.Sprintf("- It works in a git worktree of %s, on the same branch as before.", dir))
	}
	if short, _ := projectGit(ctx, tree.Path, "rev-parse", "--is-shallow-repository"); short == "true" {
		notes = append(notes, "- Git has the recent commits only. If git log, blame, merge or rebase needs more: git fetch --unshallow origin")
	}
	return notes, nil
}

// pickBranch finds a name for the chat's branch and a folder for its worktree.
// A branch of that name that nobody uses and that has nothing of its own, such
// as the one a chat left when it moved away, is used again.
func (s *Service) pickBranch(ctx context.Context, repo workTree, want string, tree *Worktree) error {
	if branchRef(ctx, repo, want) == "" {
		want = "moved-chat"
	}
	list, err := repo.git(ctx, "worktree", "list", "--porcelain")
	if err != nil {
		return err
	}
	used := strings.Split(list, "\n")
	for i := 1; i < 100; i++ {
		name := want
		if i > 1 {
			name = fmt.Sprintf("%s-%d", want, i)
		}
		// A linked folder counts as taken even if what it points to is gone.
		path := filepath.Join(s.Worktrees, filepath.FromSlash(name))
		if _, err := os.Lstat(path); err == nil {
			continue
		}
		ref := "refs/heads/" + name
		at, _ := repo.git(ctx, "rev-parse", "--verify", "-q", ref)
		at = strings.TrimSpace(at)
		if at == "" {
			// feature can't exist beside feature/x.
			if _, err := repo.git(ctx, "update-ref", ref, tree.Head, ""); err != nil {
				continue
			}
			if _, err := repo.git(ctx, "update-ref", "-d", ref, tree.Head); err != nil {
				return err
			}
			tree.Path, tree.Branch = path, name
			return nil
		}
		if slices.Contains(used, "branch "+ref) {
			continue
		}
		if _, err := repo.git(ctx, "merge-base", "--is-ancestor", at, tree.Head); err != nil {
			continue
		}
		tree.Path, tree.Branch, tree.Was = path, name, at
		return nil
	}
	return fmt.Errorf("there are too many branches called %s", want)
}

// moveActivate brings the copy into use. A repeated request gets the same
// answer, and one for a copy that was given up never brings it back.
func (s *Service) moveActivate(peer cloudauth.Peer, chat string) (moveAnswer, error) {
	owner := ownerOf(peer.ID, chat)
	defer s.lockHub(s.heldDir(owner))()
	return s.activate(owner, chat)
}

func (s *Service) activate(owner, chat string) (moveAnswer, error) {
	if there, err := s.Chats.About(chat); err != nil {
		return moveAnswer{}, err
	} else if there != nil {
		s.clearHeld(owner)
		return moveAnswer{Active: true}, nil
	}
	a, err := s.loadHeld(owner)
	if err != nil || a == nil {
		return moveAnswer{}, err
	}
	if a.Tree != nil && a.Tree.Was != "" {
		// Otherwise deleting the chat that had this branch before would take the
		// branch from this one.
		if err := s.Chats.Taken(a.Tree.Repo, a.Tree.Branch); err != nil {
			return moveAnswer{}, err
		}
	}
	if err := s.Chats.Activate(a); err != nil {
		return moveAnswer{}, err
	}
	s.clearHeld(owner)
	return moveAnswer{Active: true}, nil
}

// clearHeld removes what was only needed until the chat was in use.
func (s *Service) clearHeld(owner string) {
	s.dropArchive(owner)
	if err := errors.Join(os.RemoveAll(s.heldDir(owner)), removeFile(s.heldDir(owner)+".json"), s.removeWorkspace(owner)); err != nil {
		slog.Warn("remote: could not clean up after a chat that arrived", "chat", owner, "error", err)
	}
}

func (s *Service) dropArchive(owner string) {
	if a, err := s.loadHeld(owner); err == nil && a != nil {
		_ = removeFile(a.Archive)
	}
}

func removeFile(path string) error {
	if err := os.Remove(path); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	return nil
}

// moveDrop gives the copy up, unless the chat is in use already.
func (s *Service) moveDrop(peer cloudauth.Peer, chat string) (moveAnswer, error) {
	owner := ownerOf(peer.ID, chat)
	defer s.lockHub(s.heldDir(owner))()
	return s.drop(owner, chat)
}

func (s *Service) drop(owner, chat string) (moveAnswer, error) {
	there, err := s.Chats.About(chat)
	if err != nil {
		return moveAnswer{}, err
	}
	if there != nil {
		return moveAnswer{Active: true}, nil
	}
	s.dropArchive(owner)
	if err := s.discard(owner); err != nil {
		return moveAnswer{}, err
	}
	return moveAnswer{}, s.removeWorkspace(owner)
}

// discard removes a copy that is not in use. Its record goes last, so that
// whatever fails is tried again.
func (s *Service) discard(owner string) error {
	a, err := s.loadHeld(owner)
	if err != nil || a == nil {
		return err
	}
	s.Chats.Discard(a)
	if a.Tree != nil {
		a.Tree.remove(context.Background())
	}
	if a.Made != "" {
		if err := os.RemoveAll(a.Made); err != nil {
			return err
		}
	}
	return errors.Join(os.RemoveAll(s.heldDir(owner)), removeFile(s.heldDir(owner)+".json"))
}

func (t *Worktree) remove(ctx context.Context) {
	repo := workTree{gitDir: t.GitDir}
	_, _ = repo.git(ctx, "worktree", "remove", "--force", t.Path)
	_ = os.RemoveAll(t.Path)
	_, _ = repo.git(ctx, "worktree", "prune")
	// Only as long as nobody else committed to it.
	ref := "refs/heads/" + t.Branch
	if t.Was != "" {
		_, _ = repo.git(ctx, "update-ref", ref, t.Was, t.Head)
	} else if _, err := repo.git(ctx, "update-ref", "-d", ref, t.Head); err == nil {
		_, _ = repo.git(ctx, "config", "--remove-section", "branch."+t.Branch)
	}
}

// sweepHeld gives up copies whose own server has not asked for them in a long
// time. If it still does, it hears that the chat is not here and keeps it.
func (s *Service) sweepHeld() {
	records, _ := filepath.Glob(filepath.Join(s.Dir, "remote", "moves", "in", "*.json"))
	for _, path := range records {
		owner := strings.TrimSuffix(filepath.Base(path), ".json")
		func() {
			defer s.lockHub(s.heldDir(owner))()
			a, err := s.loadHeld(owner)
			if err != nil || a == nil || time.Since(a.Since) < heldFor {
				return
			}
			if _, err := s.drop(owner, a.Chat); err != nil {
				slog.Warn("remote: could not remove a chat that was never collected", "chat", a.Chat, "error", err)
			}
		}()
	}
}
