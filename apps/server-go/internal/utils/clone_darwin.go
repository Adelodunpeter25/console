//go:build darwin

package utils

import (
	"os"

	"golang.org/x/sys/unix"
)

// cloneFile is an APFS clone-on-write copy. Other filesystems fall back to
// the ordinary copy in CopyFile.
func cloneFile(src, dst string, mode os.FileMode) (bool, error) {
	if err := unix.Clonefile(src, dst, 0); err != nil {
		_ = os.Remove(dst)
		return false, nil
	}
	return true, nil
}
