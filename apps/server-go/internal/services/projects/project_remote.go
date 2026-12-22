package projects

import (
	"context"
	"os/exec"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// remoteLookupTimeout bounds one `git remote get-url`. A project on a slow or
// unmounted disk must not hold up the whole list.
const remoteLookupTimeout = 2 * time.Second

// remoteCacheTTL is how long a folder's origin is trusted. Short enough that a
// `git remote add` shows up on the next list within the half minute, long
// enough that listing projects, which the clients do on every refresh and
// every poll, does not run git for each project each time.
const remoteCacheTTL = 30 * time.Second

type cachedRemote struct {
	url string
	at  time.Time
}

var (
	remoteMu    sync.Mutex
	remoteCache = map[string]cachedRemote{}
)

// originURL is the project folder's origin remote, or "" when it has none or
// git cannot answer. A worktree shares its repository's remote, so it resolves
// the same way. Answers, including "no remote", are cached for remoteCacheTTL.
func originURL(dir string) string {
	remoteMu.Lock()
	if hit, ok := remoteCache[dir]; ok && time.Since(hit.at) < remoteCacheTTL {
		remoteMu.Unlock()
		return hit.url
	}
	remoteMu.Unlock()

	ctx, cancel := context.WithTimeout(context.Background(), remoteLookupTimeout)
	defer cancel()
	url := ""
	if out, err := exec.CommandContext(ctx, "git", "-C", dir, "remote", "get-url", "origin").Output(); err == nil {
		url = strings.TrimSpace(string(out))
	}
	remoteMu.Lock()
	remoteCache[dir] = cachedRemote{url: url, at: time.Now()}
	remoteMu.Unlock()
	return url
}

// withProjectKey fills in the key. It is computed when the project is read, not
// stored, so a remote added later is picked up once the cache entry expires.
func withProjectKey(p types.ProjectInfo) types.ProjectInfo {
	p.ProjectKey = ProjectKey(originURL(p.Path), utils.InstallID(), p.Path)
	p.Branch = currentBranch(p.Path)
	return p
}

// withProjectKeys fills in every key at once, so a slow folder costs one
// timeout for the whole list instead of one per project.
func withProjectKeys(list []types.ProjectInfo) []types.ProjectInfo {
	var wg sync.WaitGroup
	for i := range list {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			list[i] = withProjectKey(list[i])
		}(i)
	}
	wg.Wait()
	return list
}
