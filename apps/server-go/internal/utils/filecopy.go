// Fast file copy shared by boxes and worktrees. Where the filesystem
// supports it (APFS clonefile on macOS, reflink ioctls on Linux) the copy
// shares blocks until either side writes; elsewhere it falls back to an
// ordinary read/write copy.
package utils

import (
	"io"
	"os"
	"path/filepath"
	"sync"
)

var (
	cloneMu      sync.Mutex
	cloneChecked bool
	cloneUsable  bool
)

// CopyFile copies src to dst, creating dst's parent directory first. It
// never overwrites an existing dst. mode 0 means 0644; otherwise the mode
// is applied to the destination, so callers pass the source's permissions.
func CopyFile(src, dst string, mode os.FileMode) error {
	if mode == 0 {
		mode = 0o644
	}
	if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
		return err
	}
	cloned, err := tryCloneFile(src, dst, mode)
	if err != nil {
		return err
	}
	if !cloned {
		in, err := os.Open(src)
		if err != nil {
			return err
		}
		defer in.Close()
		out, err := os.OpenFile(dst, os.O_CREATE|os.O_EXCL|os.O_WRONLY, mode)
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
	return os.Chmod(dst, mode)
}

// tryCloneFile only probes clone support once. Filesystems without reflink
// would otherwise pay a failed ioctl for every single file.
func tryCloneFile(src, dst string, mode os.FileMode) (bool, error) {
	cloneMu.Lock()
	checked, usable := cloneChecked, cloneUsable
	cloneMu.Unlock()
	if checked && !usable {
		return false, nil
	}
	cloned, err := cloneFile(src, dst, mode)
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
