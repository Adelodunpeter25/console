//go:build linux

package box

import (
	"os"

	"golang.org/x/sys/unix"
)

// cloneFile uses a reflink copy when the filesystem supports it. Unsupported
// filesystems fall back to an ordinary read/write copy in copyFile.
func cloneFile(src, dst string) (bool, error) {
	in, err := os.Open(src)
	if err != nil {
		return false, err
	}
	defer in.Close()
	out, err := os.OpenFile(dst, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o600)
	if err != nil {
		return false, err
	}
	err = unix.IoctlFileClone(int(out.Fd()), int(in.Fd()))
	closeErr := out.Close()
	if err != nil || closeErr != nil {
		_ = os.Remove(dst)
		return false, nil
	}
	return true, nil
}
