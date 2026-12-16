// Session boxes: independent copies of a project folder for one session.
// A box uses the project's .gitignore to leave generated folders behind, keeps
// local .env files, and never links back to the source folder.
package box

import (
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Root is where boxes live. CONSOLE_BOXES_DIR wins so tests and alternate
// installs can keep their boxes separate from the normal dev/prod root.
func Root() string {
	if override := os.Getenv("CONSOLE_BOXES_DIR"); override != "" {
		if abs, err := filepath.Abs(override); err == nil {
			return abs
		}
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
	Source string
}

func (i Info) Name() string { return filepath.Base(i.Path) }

// Create copies source into a fresh box under Root. Gitignored build output is
// left behind; source, uncommitted work and local .env files travel.
func Create(source string) (Info, error) {
	if !Supported() {
		return Info{}, ErrUnsupported
	}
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
		path := filepath.Join(root, utils.RandomCodename())
		if _, err := os.Stat(path); err == nil {
			continue
		}
		if err := copyProject(src, path); err != nil {
			_ = os.RemoveAll(path)
			return Info{}, err
		}
		return Info{Path: path, Source: src}, nil
	}
	return Info{}, errors.New("could not pick a unique box name; please retry")
}

func copyProject(src, dst string) error {
	if err := os.MkdirAll(dst, 0o755); err != nil {
		return err
	}
	files, isGit := gitCopyList(src)
	if !isGit {
		return copyTree(src, dst)
	}
	for _, rel := range files {
		if skipBoxPath(rel) || rel == ".git" || strings.HasPrefix(rel, ".git"+string(filepath.Separator)) {
			continue
		}
		if err := copyPath(src, dst, rel, nil); err != nil {
			return err
		}
	}
	if isDirectGitDir(src) {
		return copyPath(src, dst, ".git", nil)
	}
	return nil
}

// gitCopyList returns tracked and untracked non-ignored files, plus ignored
// .env files. Every nested .gitignore is honoured by git itself.
func gitCopyList(src string) ([]string, bool) {
	if out, err := gitIn(src, "rev-parse", "--show-toplevel"); err != nil || strings.TrimSpace(string(out)) == "" {
		return nil, false
	}
	included, err := gitIn(src, "ls-files", "-z", "--cached", "--others", "--exclude-standard")
	if err != nil {
		return nil, false
	}
	// --directory collapses ignored trees; walking every ignored backup or
	// dependency file just to find .env files was the dominant copy cost.
	ignored, err := gitIn(src, "ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--directory")
	if err != nil {
		return nil, false
	}
	files := make([]string, 0, len(splitNull(included)))
	for _, name := range splitNull(included) {
		if name != "" && !isInternalPath(name) {
			files = append(files, filepath.FromSlash(name))
		}
	}
	for _, name := range splitNull(ignored) {
		rel := filepath.FromSlash(name)
		if rel != "" && !isInternalPath(rel) && isLocalEnv(rel) {
			files = append(files, rel)
		}
	}
	slices.Sort(files)
	return slices.Compact(files), true
}

func isInternalPath(rel string) bool {
	return rel == ".git" || strings.HasPrefix(rel, ".git"+string(filepath.Separator)) || skipBoxPath(rel)
}

func gitIn(dir string, args ...string) ([]byte, error) {
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	return cmd.Output()
}

func splitNull(raw []byte) []string {
	return strings.Split(strings.TrimSuffix(string(raw), "\x00"), "\x00")
}

func isLocalEnv(rel string) bool {
	return strings.HasPrefix(filepath.Base(rel), ".env")
}

func isDirectGitDir(src string) bool {
	st, err := os.Lstat(filepath.Join(src, ".git"))
	return err == nil && st.IsDir()
}

func skipBoxPath(rel string) bool {
	if rel == ".box-tmp" || rel == ".box-cache" {
		return true
	}
	return strings.HasPrefix(rel, ".box-cache"+string(filepath.Separator)) ||
		strings.HasPrefix(rel, ".box-tmp"+string(filepath.Separator))
}

func copyPath(src, dst, rel string, skip func(string) bool) error {
	source := filepath.Join(src, rel)
	target := filepath.Join(dst, rel)
	info, err := os.Lstat(source)
	if err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	if skip != nil && skip(rel) {
		return nil
	}
	switch {
	case info.IsDir():
		if err := os.MkdirAll(target, info.Mode().Perm()|0o700); err != nil {
			return err
		}
		entries, err := os.ReadDir(source)
		if err != nil {
			return err
		}
		for _, entry := range entries {
			child := filepath.Join(rel, entry.Name())
			if err := copyPath(src, dst, child, skip); err != nil {
				return err
			}
		}
		return os.Chmod(target, info.Mode().Perm()|0o700)
	case info.Mode()&os.ModeSymlink != 0:
		link, err := os.Readlink(source)
		if err != nil {
			return err
		}
		return os.Symlink(link, target)
	case info.Mode().IsRegular():
		return copyFile(source, target, info.Mode().Perm())
	default:
		return nil
	}
}

func copyTree(src, dst string) error {
	if err := os.MkdirAll(dst, 0o755); err != nil {
		return err
	}
	return copyPath(src, dst, ".", func(rel string) bool {
		return skipBoxPath(rel) || rel != "." && defaultSkipped(rel)
	})
}

func defaultSkipped(rel string) bool {
	for _, part := range strings.Split(rel, string(filepath.Separator)) {
		switch part {
		case "node_modules", "target", ".build", "DerivedData", ".gradle", ".next", "dist", "build", "Pods", ".venv", "__pycache__", ".cache", "coverage":
			return true
		}
	}
	return false
}

var (
	cloneMu      sync.Mutex
	cloneChecked bool
	cloneUsable  bool
)

// tryCloneFile only probes clone support once. Filesystems without reflink
// would otherwise pay a failed ioctl for every single file.
func tryCloneFile(src, dst string) (bool, error) {
	cloneMu.Lock()
	checked, usable := cloneChecked, cloneUsable
	cloneMu.Unlock()
	if checked && !usable {
		return false, nil
	}
	cloned, err := cloneFile(src, dst)
	if err != nil {
		return false, err
	}
	cloneMu.Lock()
	cloneChecked = true
	if cloned {
		cloneUsable = true
	}
	cloneMu.Unlock()
	return cloned, nil
}

func copyFile(src, dst string, mode os.FileMode) error {
	if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
		return err
	}
	if cloned, err := tryCloneFile(src, dst); err != nil {
		return err
	} else if !cloned {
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
		if err := out.Close(); err != nil {
			return err
		}
	}
	return os.Chmod(dst, mode|0o600)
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
