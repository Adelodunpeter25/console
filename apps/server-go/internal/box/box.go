// Session boxes: independent copies of a project folder for one session.
// A box copies whatever is on disk, git repository or not, and never links
// back to the source folder after it is created.
package box

import (
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"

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

// Create copies source into a fresh box under Root. Hidden files, ignored
// config, dependencies and uncommitted work all travel with the copy.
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
		path := filepath.Join(root, "box-"+utils.RandomID()[:12])
		if _, err := os.Stat(path); err == nil {
			continue
		}
		if err := copyTree(src, path); err != nil {
			_ = os.RemoveAll(path)
			return Info{}, err
		}
		return Info{Path: path, Source: src}, nil
	}
	return Info{}, errors.New("could not pick a unique box name; please retry")
}

func copyTree(src, dst string) error {
	return filepath.WalkDir(src, func(path string, entry os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(src, path)
		if err != nil {
			return err
		}
		if rel == "." {
			return os.MkdirAll(dst, 0o755)
		}
		if rel == ".box-tmp" {
			return nil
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

// Remove deletes a box only when it lives under Root, so a bad session row
// cannot delete an unrelated directory.
func Remove(path string) error {
	rel, err := filepath.Rel(Root(), filepath.Clean(path))
	if err != nil || rel == "." || rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) {
		return fmt.Errorf("refusing to remove %q: outside box root", path)
	}
	return os.RemoveAll(path)
}
