// Package version carries the server's own version string.
//
// It lives in its own package because two unrelated consumers need it: the
// CLI's --version flag and the server identity that a pairing URL advertises.
// Putting it in either would make the other import something it does not
// otherwise need.
package version

import "runtime/debug"

// Version is the Console server version. Bump on every release.
const Version = "1.0.1"

// Commit is the short git commit this binary was built from, or Version when
// the build carries none (go run, or a build outside a git checkout).
func Commit() string {
	if info, ok := debug.ReadBuildInfo(); ok {
		for _, s := range info.Settings {
			if s.Key == "vcs.revision" && len(s.Value) >= 7 {
				return s.Value[:7]
			}
		}
	}
	return Version
}
