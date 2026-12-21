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
// Chromium Console already owns; without it the built-in driver is used.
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
		Description: "Browser driver the server uses for agent browsing when installed (falls back to the built-in driver otherwise).",
		InstallURL:  "https://agent-browser.dev",
		InstallHint: "npm install -g agent-browser && agent-browser install",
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

// InstallAgentBrowser installs the CLI with npm when node/npm are present.
// It never touches the browser download: agent-browser attaches to the
// Chromium Console launches, so `agent-browser install` is unnecessary.
func InstallAgentBrowser(ctx context.Context) (IntegrationInfo, error) {
	if CheckAgentBrowser().Installed {
		return CheckAgentBrowser(), nil
	}
	npm, err := exec.LookPath("npm")
	if err != nil {
		return IntegrationInfo{}, fmt.Errorf("npm is required to install Agent Browser automatically — install it from https://nodejs.org, then retry")
	}
	ctx, cancel := context.WithTimeout(ctx, 5*time.Minute)
	defer cancel()
	cmd := exec.CommandContext(ctx, npm, "install", "-g", "agent-browser")
	out, err := cmd.CombinedOutput()
	if err != nil {
		return IntegrationInfo{}, fmt.Errorf("npm install -g agent-browser failed: %s", firstLines(string(out), 5))
	}
	info := CheckAgentBrowser()
	if !info.Installed {
		return IntegrationInfo{}, fmt.Errorf("agent-browser installed but does not resolve; check PATH")
	}
	return info, nil
}
