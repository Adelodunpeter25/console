package fs

import (
	"context"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

var ignoredCacheTTL = 2 * time.Second

// ignoredCache is a short-lived set of git-ignored paths per checkout root.
// The tree endpoints list a checkout repeatedly on fs events, while the ignore
// rules only change when .gitignore or the index changes; the TTL also keeps
// a failing git command from being retried on every request.
type ignoredCache struct {
	mu    sync.Mutex
	items map[string]ignoredCacheItem
}

type ignoredCacheItem struct {
	paths map[string]bool
	at    time.Time
}

var ignoredPaths = &ignoredCache{items: make(map[string]ignoredCacheItem)}

// IgnoredPaths returns the git-ignored paths reported by git for root, as
// root-relative slash paths. Directories are included as their own entries so
// callers can mark an entire subtree from one result. A failed or slow git
// command yields an empty set rather than stalling a directory listing.
func IgnoredPaths(root string) map[string]bool {
	ignoredPaths.mu.Lock()
	item, ok := ignoredPaths.items[root]
	if ok && time.Since(item.at) <= ignoredCacheTTL {
		ignoredPaths.mu.Unlock()
		return item.paths
	}
	ignoredPaths.mu.Unlock()

	paths := ignoredSet(root)
	ignoredPaths.mu.Lock()
	ignoredPaths.items[root] = ignoredCacheItem{paths: paths, at: time.Now()}
	ignoredPaths.mu.Unlock()
	return paths
}

func ignoredSet(root string) map[string]bool {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, "git", "-C", root, "ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z")
	out, err := cmd.Output()
	if err != nil {
		return map[string]bool{}
	}
	set := make(map[string]bool)
	for _, rel := range strings.Split(string(out), "\x00") {
		if rel != "" {
			set[filepath.ToSlash(rel)] = true
		}
	}
	return set
}
