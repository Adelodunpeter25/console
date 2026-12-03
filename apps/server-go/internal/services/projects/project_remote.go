package projects

import (
	"context"
	"os/exec"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// remoteLookupTimeout bounds one `git remote get-url`. A project on a slow or
// unmounted disk must not hold up the whole list.
const remoteLookupTimeout = 2 * time.Second

// originURL is the project folder's origin remote, or "" when it has none or
// git cannot answer. A worktree shares its repository's remote, so it resolves
// the same way.
func originURL(dir string) string {
	ctx, cancel := context.WithTimeout(context.Background(), remoteLookupTimeout)
	defer cancel()
	out, err := exec.CommandContext(ctx, "git", "-C", dir, "remote", "get-url", "origin").Output()
	if err != nil {
		return ""
	}
	return strings.TrimSpace(string(out))
}

// withProjectKey fills in the key. It is computed when the project is read, not
// stored, so a remote added later is picked up on the next list.
func withProjectKey(p types.ProjectInfo) types.ProjectInfo {
	p.ProjectKey = ProjectKey(originURL(p.Path), utils.InstallID(), p.Path)
	return p
}
