// Session boxes: a full, independent copy of a project folder for one session.
// A box never shares git metadata with its source, so experiments in it cannot
// move branches or history in the original checkout. The source only has to
// exist on disk: it need not be a git repo or have a remote.
package box

import (
	"errors"
	"fmt"
	"io"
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

// Create copies the source folder into a fresh box under Root. Git history,
// ignored files, and uncommitted work all travel with the copy; no remote or
// network access is involved.
func Create(source string) (Info, error) {
	if source == "" {
		return Info{}, errors.New("box needs a source directory")
	}
	src, err := filepath.Abs(source)
	if err != nil {
		return Info{}, err
	}
	info, err := os.Stat(src)
	if err != nil || !info.IsDir() {
		return Info{}, fmt.Errorf("box source is not a directory: %s", source)
	}
	root := Root()
	if err := os.MkdirAll(root, 0o755); err != nil {
		return Info{}, err
	}
	for range 20 {
		path := filepath.Join(root, gitsvc.RandomCodename())
		if _, err := os.Stat(path); err == nil {
			continue
		}
		if err := copyIntoBox(src, path); err != nil {
			_ = os.RemoveAll(path)
			return Info{}, err
		}
		branch := ""
		if _, err := os.Lstat(filepath.Join(path, ".git")); err == nil {
			if out, err := gitsvc.RunGit(path, "rev-parse", "--abbrev-ref", "HEAD"); err == nil {
				branch = strings.TrimSpace(out)
			}
		}
		_ = ignoreBoxTmp(path)
		return Info{Path: path, Repo: src, Branch: branch}, nil
	}
	return Info{}, errors.New("could not pick a unique box name; please retry")
}

// copyIntoBox copies ordinary projects as-is. A linked worktree's .git is a
// pointer file, so its metadata is cloned locally first: that keeps the box
// independent of the source repository without needing a remote.
func copyIntoBox(src, dst string) error {
	gitEntry := filepath.Join(src, ".git")
	if st, err := os.Lstat(gitEntry); err == nil && !st.IsDir() {
		return copyFromWorktree(src, dst)
	}
	return copyTree(src, dst, "")
}

func copyFromWorktree(src, dst string) error {
	if err := copyTree(src, dst, ".git"); err != nil {
		return err
	}
	meta, err := os.MkdirTemp(Root(), ".box-meta-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(meta)
	if _, err := gitsvc.RunGit("", "clone", "--quiet", "--no-hardlinks", src, meta); err != nil {
		return err
	}
	return os.Rename(filepath.Join(meta, ".git"), filepath.Join(dst, ".git"))
}

// copyTree copies files, directories, modes and symlinks. skip is one root
// entry to leave out (the linked worktree's .git pointer).
func copyTree(src, dst, skip string) error {
	return filepath.WalkDir(src, func(path string, entry os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(src, path)
		if err != nil || rel == "." || rel == skip || rel == ".box-tmp" {
			if rel == "." && err == nil {
				return os.MkdirAll(dst, 0o755)
			}
			return err
		}
		target := filepath.Join(dst, rel)
		mode := entry.Type().Perm()
		switch {
		case entry.IsDir():
			if err := os.MkdirAll(target, mode|0o700); err != nil {
				return err
			}
			return os.Chmod(target, mode|0o700)
		case entry.Type()&os.ModeSymlink != 0:
			link, err := os.Readlink(path)
			if err != nil {
				return err
			}
			return os.Symlink(link, target)
		case entry.Type().IsRegular():
			return copyFile(path, target, mode)
		default:
			return nil
		}
	})
}

func copyFile(src, dst string, mode os.FileMode) error {
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	out, err := os.OpenFile(dst, os.O_CREATE|os.O_EXCL|os.O_WRONLY, mode|0o600)
	if err != nil {
		return err
	}
	if _, err := io.Copy(out, in); err != nil {
		out.Close()
		return err
	}
	return out.Close()
}

// ignoreBoxTmp keeps the private temp folder out of the box's git status.
func ignoreBoxTmp(path string) error {
	gitDir := filepath.Join(path, ".git")
	if st, err := os.Stat(gitDir); err != nil || !st.IsDir() {
		return nil
	}
	infoDir := filepath.Join(gitDir, "info")
	if err := os.MkdirAll(infoDir, 0o755); err != nil {
		return err
	}
	f, err := os.OpenFile(filepath.Join(infoDir, "exclude"), os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o644)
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
