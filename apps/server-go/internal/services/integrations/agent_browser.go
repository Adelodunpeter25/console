package integrations

import (
	"context"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
)

// Agent Browser is Vercel's CLI browser driver for AI agents. When it is
// installed the server's browser backend uses it over CDP against the
// Chromium Console already owns; without it browser actions fail with
// install instructions (there is no fallback engine).
// Detection mirrors CheckGhCLI: PATH first, then the managed user bin dir.

var ErrAgentBrowserPlatformUnsupported = errors.New("automatic Agent Browser install is not supported on this platform")

const agentBrowserVersionTimeout = 5 * time.Second

func agentBrowserExeName() string {
	if isWindows() {
		return "agent-browser.cmd"
	}
	return "agent-browser"
}

func isWindows() bool { return os.Getenv("OS") == "Windows_NT" }

// CheckAgentBrowser reports whether the agent-browser CLI resolves.
func CheckAgentBrowser() IntegrationInfo {
	info := IntegrationInfo{
		ID:          "agent-browser",
		Name:        "Agent Browser",
		Description: "Required browser driver for agent browsing. The browser tool fails with install instructions until this is installed.",
		InstallURL:  "https://agent-browser.dev",
		InstallHint: "bun add -g agent-browser  (or: npm install -g agent-browser --prefix ~/.local)",
	}
	path, err := exec.LookPath("agent-browser")
	if err != nil {
		candidate := filepath.Join(UserBinDir(), agentBrowserExeName())
		if _, statErr := os.Stat(candidate); statErr != nil {
			return info
		}
		path = candidate
	}
	info.Installed = true
	info.Path = path
	if v, err := agentBrowserVersion(path); err == nil {
		info.Version = v
	}
	applyLatestVersion(&info, agentBrowserLatestVersion)
	return info
}

func agentBrowserVersion(path string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), agentBrowserVersionTimeout)
	defer cancel()
	out, err := exec.CommandContext(ctx, path, "--version").Output()
	if err != nil {
		return "", err
	}
	return strings.TrimSpace(string(out)), nil
}

// InstallAgentBrowser installs the CLI as a first-class user-local binary:
// Bun when present (bun add -g, which lands in ~/.bun/bin), otherwise npm
// with an explicit user prefix (~/.local). Never a bare `npm install -g`:
// npm's default prefix is often a system dir (/usr/local) the server user
// cannot write, which fails with EACCES/mkdir there. It never touches the
// browser download: agent-browser attaches to the Chromium Console
// launches, so `agent-browser install` is unnecessary.
func InstallAgentBrowser(ctx context.Context) (IntegrationInfo, error) {
	return installAgentBrowser(ctx, false)
}

// UpdateAgentBrowser installs the latest Agent Browser release. Same
// bun-first/user-local paths as install; force skips the already-installed
// no-op so the package is replaced with the newest published version.
func UpdateAgentBrowser(ctx context.Context) (IntegrationInfo, error) {
	return installAgentBrowser(ctx, true)
}

func installAgentBrowser(ctx context.Context, force bool) (IntegrationInfo, error) {
	if !force && CheckAgentBrowser().Installed {
		return CheckAgentBrowser(), nil
	}
	ctx, cancel := context.WithTimeout(ctx, 5*time.Minute)
	defer cancel()

	if bun, err := exec.LookPath("bun"); err == nil {
		out, runErr := exec.CommandContext(ctx, bun, "add", "-g", "agent-browser").CombinedOutput()
		if runErr != nil {
			return IntegrationInfo{}, fmt.Errorf("bun add -g agent-browser failed: %s", firstLines(string(out), 5))
		}
		if info := CheckAgentBrowser(); info.Installed {
			return info, nil
		}
		return IntegrationInfo{}, fmt.Errorf("agent-browser installed with bun but does not resolve; ensure ~/.bun/bin is on PATH")
	}

	npmBin, lookErr := exec.LookPath("npm")
	if lookErr != nil {
		return IntegrationInfo{}, fmt.Errorf("install Bun (https://bun.sh) or Node.js/npm (https://nodejs.org) to install Agent Browser automatically, then retry")
	}
	prefix := filepath.Join(filepath.Dir(UserBinDir()), "npm-prefix")
	_ = os.MkdirAll(prefix, 0o755)
	out, runErr := exec.CommandContext(ctx, npmBin, "install", "-g", "--prefix", prefix, "agent-browser").CombinedOutput()
	if runErr != nil {
		return IntegrationInfo{}, fmt.Errorf("npm install -g agent-browser failed: %s", firstLines(string(out), 5))
	}
	if binDir := filepath.Join(prefix, "bin"); !strings.Contains(os.Getenv("PATH"), binDir) {
		_ = os.Setenv("PATH", os.Getenv("PATH")+string(os.PathListSeparator)+binDir)
	}
	if info := CheckAgentBrowser(); info.Installed {
		_ = os.MkdirAll(UserBinDir(), 0o755)
		_ = os.Symlink(filepath.Join(prefix, "bin", agentBrowserExeName()), filepath.Join(UserBinDir(), agentBrowserExeName()))
		return info, nil
	}
	return IntegrationInfo{}, fmt.Errorf("agent-browser installed but does not resolve; check PATH")
}
