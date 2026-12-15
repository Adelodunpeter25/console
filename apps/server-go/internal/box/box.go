// Session boxes: a full, independent copy of a project for one session.
// A box never shares git metadata with its source repository, so experiments
// in it cannot move branches or history in the original checkout.
package box

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"

	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
)

// Root is where boxes live. CONSOLE_BOXES_DIR wins so tests and alternate
// installs can keep their boxes separate from the normal dev/prod root.
func Root() string {
	if override := os.Getenv("CONSOLE_BOXES_DIR"); override != "" {
		return override
	}
	home, _ := os.UserHomeDir()
	folder := "console"
	if utils.ConsoleMode() == "dev" {
		folder = "console-dev"
	}
	return filepath.Join(home, folder, "boxes")
}

// Info describes a provisioned box.
type Info struct {
	Path   string
	Repo   string
	Branch string
}

// Create clones repo into a fresh box under Root. The clone uses no git
// worktree link and no hardlinks, so its objects are its own.
func Create(repo string) (Info, error) {
	if repo == "" {
		return Info{}, errors.New("box needs a source repository")
	}
	if isGit, err := gitsvc.RunGit(repo, "rev-parse", "--is-inside-work-tree"); err != nil || strings.TrimSpace(isGit) != "true" {
		return Info{}, gitsvc.ErrNotGitRepo
	}
	if _, err := gitsvc.RunGit(repo, "rev-parse", "--verify", "HEAD"); err != nil {
		return Info{}, gitsvc.ErrUnbornHEAD
	}
	root := Root()
	if err := os.MkdirAll(root, 0o755); err != nil {
		return Info{}, err
	}
	for range 20 {
		path := filepath.Join(root, gitsvc.RandomCodename())
		if _, err := gitsvc.RunGit("", "clone", "--quiet", "--no-hardlinks", repo, path); err == nil {
			branch, err := gitsvc.RunGit(path, "rev-parse", "--abbrev-ref", "HEAD")
			if err != nil {
				_ = os.RemoveAll(path)
				return Info{}, err
			}
			ignoreBoxTmp(path)
			return Info{Path: path, Repo: repo, Branch: strings.TrimSpace(branch)}, nil
		} else if !strings.Contains(err.Error(), "already exists") {
			return Info{}, err
		}
	}
	return Info{}, errors.New("could not pick a unique box name; please retry")
}

// ignoreBoxTmp keeps the private temp folder out of the box's git status.
func ignoreBoxTmp(path string) error {
	file := filepath.Join(path, ".git", "info", "exclude")
	f, err := os.OpenFile(file, os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o644)
	if err != nil {
		return err
	}
	defer f.Close()
	_, err = f.WriteString("\n.box-tmp/\n")
	return err
}

// Remove deletes a box only when it lives under Root, so a bad session row
// cannot delete an unrelated directory.
func Remove(path string) error {
	rel, err := filepath.Rel(Root(), filepath.Clean(path))
	if err != nil || rel == "." || rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) {
		return fmt.Errorf("refusing to remove %q: outside box root", path)
	}
	return os.RemoveAll(path)
}
