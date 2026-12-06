// Build identity for the multi-call binary.
//
// There are no version tags: every push to main rebuilds the rolling release,
// so "which build is this?" is answered by the commit and build time rather
// than by a semantic version. Both are injected by the linker; an uninjected
// build (go build, go run, a dev loop) falls back to the VCS stamp Go embeds
// automatically, which still tells two local builds apart.
package commands

import (
	"fmt"
	"runtime"
	"runtime/debug"
	"strings"
	"time"
)

// Set by -ldflags at release time:
//
//	-X github.com/.../internal/cli/commands.buildCommit=<sha>
//	-X github.com/.../internal/cli/commands.buildDate=<RFC3339>
var (
	buildCommit = ""
	buildDate   = ""
)

// BuildVersion is the one-line build identity, e.g.
// "8f2c1ab 2026-12-06 linux/amd64".
func BuildVersion() string {
	parts := []string{BuildCommit()}
	if date := BuildTime(); date != "" {
		parts = append(parts, date)
	}
	parts = append(parts, runtime.GOOS+"/"+runtime.GOARCH)
	return strings.Join(parts, " ")
}

// BuildCommit is the short commit this binary was built from, or "dev" when
// neither the linker nor Go's VCS stamp supplied one.
func BuildCommit() string {
	if buildCommit != "" {
		return ShortSHA(buildCommit)
	}
	return ShortSHA(vcsSetting("vcs.revision"))
}

// BuildTime is the injected build timestamp, the VCS commit time Go records,
// or empty.
func BuildTime() string {
	if buildDate != "" {
		return buildDate
	}
	if revTime := vcsSetting("vcs.time"); revTime != "" {
		if t, err := time.Parse(time.RFC3339, revTime); err == nil {
			return t.UTC().Format("2006-01-02")
		}
		return revTime
	}
	return ""
}

// vcsSetting reads one of the build settings Go stamps into a binary built
// from a checkout ("vcs.revision", "vcs.time", "vcs.modified").
func vcsSetting(key string) string {
	info, ok := debug.ReadBuildInfo()
	if !ok {
		return ""
	}
	for _, s := range info.Settings {
		if s.Key == key {
			return s.Value
		}
	}
	return ""
}

// ShortSHA trims a full sha to the seven characters people actually read, and
// calls anything unrecognised "dev".
func ShortSHA(rev string) string {
	rev = strings.TrimSpace(rev)
	if rev == "" {
		return "dev"
	}
	if len(rev) > 7 {
		return rev[:7]
	}
	return rev
}

// VersionString is what `console --version` prints.
func VersionString() string {
	return fmt.Sprintf("console %s", BuildVersion())
}
