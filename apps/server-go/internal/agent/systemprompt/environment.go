// Environment / workstation info for the system prompt.
package systemprompt

import (
	"os"
	"path/filepath"
	"runtime"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/sandbox"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// EnvironmentInfo is the host/environment summary shown in the workstation
// block of the system prompt. Only session-stable facts belong here: the
// date and git branch are omitted on purpose — they go stale in a cached
// prompt, and the model can look both up with `date` and `git branch`
// whenever a task actually needs them. BoxPath is set when cwd sits inside
// a session box: like cwd, it never changes within a session. WorktreePath
// and WorktreeBranch are set when cwd sits inside a linked git worktree
// (Console-created or hand-made): the branch is kept only there because
// the worktree rules depend on it, and the workstation block is Setup, so
// a branch switch surfaces as a section update, never a cached-prefix rewrite.
type EnvironmentInfo struct {
	Cwd            string
	OS             string
	Arch           string
	Model          string
	Shell          string
	BoxPath        string
	WorktreePath   string
	WorktreeBranch string
	Sandbox        bool
}

// CollectEnvironmentInfo gathers cwd/OS/arch for the workstation block.
func CollectEnvironmentInfo(cwd, model string) EnvironmentInfo {
	abs, err := filepath.Abs(cwd)
	if err != nil {
		abs = cwd
	}
	info := EnvironmentInfo{
		Cwd:   abs,
		OS:    runtime.GOOS,
		Arch:  runtime.GOARCH,
		Model: model,
		Shell: utils.ShellLabel(),
	}
	if root, ok := box.RootFor(abs); ok {
		info.BoxPath = root
	}
	if path, branch := linkedWorktree(abs); path != "" {
		info.WorktreePath = path
		info.WorktreeBranch = branch
	}
	// Set by the in-VM console bridge bootstrap on any provider. Static for
	// the life of the session, so it never changes the cached prompt prefix.
	info.Sandbox = os.Getenv(sandbox.SandboxEnv) == "1"
	return info
}

// linkedWorktree returns the root and branch of the linked git worktree
// enclosing cwd, or "" when there is none. A linked worktree's .git is a
// file pointing at <main>/.git/worktrees/<name>; the nearest .git decides,
// so a nested repo or submodule inside a worktree is not mistaken for it.
// Branch is "" at a detached HEAD.
func linkedWorktree(cwd string) (string, string) {
	for _, a := range AncestorDirs(cwd, "") {
		dotGit := filepath.Join(a.Dir, ".git")
		info, err := os.Stat(dotGit)
		if err != nil {
			continue
		}
		if info.IsDir() {
			return "", ""
		}
		raw, err := os.ReadFile(dotGit)
		if err != nil {
			return "", ""
		}
		link, ok := strings.CutPrefix(strings.TrimSpace(string(raw)), "gitdir:")
		if !ok {
			return "", ""
		}
		gitDir := strings.TrimSpace(link)
		if !filepath.IsAbs(gitDir) {
			gitDir = filepath.Join(a.Dir, gitDir)
		}
		gitDir = filepath.Clean(gitDir)
		if filepath.Base(filepath.Dir(gitDir)) != "worktrees" {
			return "", ""
		}
		branch := ""
		if head, err := os.ReadFile(filepath.Join(gitDir, "HEAD")); err == nil {
			ref := strings.TrimSpace(string(head))
			branch = strings.TrimPrefix(ref, "ref: refs/heads/")
			if branch == ref {
				branch = ""
			}
		}
		return a.Dir, branch
	}
	return "", ""
}
