//go:build !windows && !linux

package terminal

// scanListeningPortsPlatform has no cheap kernel-table read on this
// platform (macOS would need libproc/sysctl walks); reporting unavailable
// keeps the caller's common-port probe as the detection path, same as
// before Windows support.
func scanListeningPortsPlatform() ([]int, bool) { return nil, false }
