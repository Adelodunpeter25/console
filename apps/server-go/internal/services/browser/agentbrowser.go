package browser

import (
	"bytes"
	"context"
	"fmt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// agent-browser (Vercel) is an optional backend: when the CLI is installed
// on the server, page actions ride it over CDP against the Chromium this
// manager already owns, so profile, lifetime, and the live screencast stay
// ours. When it is absent or a call fails, actions fall back to the built-in
// driver — the two backends are interchangeable behind handle().

var (
	abOnce     sync.Once
	abPath     string
	abResolved bool
)

// AgentBrowserPath resolves the agent-browser CLI: $AGENT_BROWSER_BIN, then
// PATH, then the managed integrations bin dir. Empty means not installed.
func AgentBrowserPath() string {
	abOnce.Do(func() {
		if p := strings.TrimSpace(os.Getenv("AGENT_BROWSER_BIN")); p != "" {
			if _, err := os.Stat(p); err == nil {
				abPath = p
				abResolved = true
				return
			}
		}
		if p, err := exec.LookPath("agent-browser"); err == nil {
			abPath = p
			abResolved = true
			return
		}
		candidate := filepath.Join(userBinDir(), "agent-browser")
		if _, err := os.Stat(candidate); err == nil {
			abPath = candidate
		}
		abResolved = true
	})
	return abPath
}

func userBinDir() string {
	if home, err := os.UserHomeDir(); err == nil && home != "" {
		return filepath.Join(home, ".local", "bin")
	}
	return ""
}

// abAvailable reports whether the agent-browser backend can be used.
func (m *Manager) abAvailable() bool { return AgentBrowserPath() != "" }

// abSession is the agent-browser session name for one chat tab. Pinned to
// the tab's CDP target so parallel chats and tabs never adopt each other's
// pages: agent-browser opens a fresh tab for this target's session and
// refuses to act if the tab is gone.
func abSession(e *tabEntry) string { return "console-" + e.id }

// abRun runs one agent-browser command against a tab in --cdp mode with a
// bounded timeout, returning combined output. A non-zero exit or timeout
// is an error the caller turns into a fallback.
func (m *Manager) abRun(ctx context.Context, e *tabEntry, args ...string) (string, error) {
	bin := AgentBrowserPath()
	if bin == "" {
		return "", fmt.Errorf("agent-browser not installed")
	}
	if e.cdpPort <= 0 {
		return "", fmt.Errorf("tab has no CDP port")
	}
	full := append([]string{"--cdp", fmt.Sprint(e.cdpPort), "--session", abSession(e)}, args...)
	runCtx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	cmd := exec.CommandContext(runCtx, bin, full...)
	cmd.Env = append(os.Environ(), "AGENT_BROWSER_PIN_TAB=1", "AGENT_BROWSER_NO_VERSION_CHECK=1")
	var out bytes.Buffer
	cmd.Stdout = &out
	cmd.Stderr = &out
	err := cmd.Run()
	if err != nil {
		return out.String(), fmt.Errorf("agent-browser %s: %w", strings.Join(args, " "), err)
	}
	return out.String(), nil
}

// abCloseSession closes one tab's agent-browser session. Closing the
// session never closes the Chromium we own.
func (m *Manager) abCloseSession(ctx context.Context, e *tabEntry) {
	if AgentBrowserPath() == "" || e.cdpPort <= 0 {
		return
	}
	_, _ = m.abRun(ctx, e, "close")
}

// abMeta refreshes a tab's cached url/title from agent-browser.
func (m *Manager) abMeta(ctx context.Context, e *tabEntry) (string, string) {
	url, err1 := m.abRun(ctx, e, "get", "url")
	title, err2 := m.abRun(ctx, e, "get", "title")
	if err1 == nil && strings.TrimSpace(url) != "" {
		e.url = strings.TrimSpace(url)
	}
	if err2 == nil {
		e.title = strings.TrimSpace(title)
	}
	return e.url, e.title
}

// abSnapshot returns agent-browser's accessibility snapshot text.
func (m *Manager) abSnapshot(ctx context.Context, e *tabEntry) (string, error) {
	return m.abRun(ctx, e, "snapshot", "-i")
}

// abEval runs JavaScript and returns the stringified result via the driver
// eval op semantics: functions are called, promises awaited, values capped.
// agent-browser eval prints the value; on failure it errors.
func (m *Manager) abEval(ctx context.Context, e *tabEntry, script string) (string, error) {
	out, err := m.abRun(ctx, e, "eval", script)
	if err != nil {
		return "", err
	}
	return strings.TrimSpace(out), nil
}

// abNavigate opens a URL in the tab's pinned session.
func (m *Manager) abNavigate(ctx context.Context, e *tabEntry, url string) error {
	_, err := m.abRun(ctx, e, "open", url)
	return err
}

// abInteract performs click/type against a ref or selector.
func (m *Manager) abInteract(ctx context.Context, e *tabEntry, action, ref, selector, text string, submit bool) (string, error) {
	target := ref
	if target == "" {
		target = selector
	}
	if target == "" {
		return "", fmt.Errorf("no ref or selector")
	}
	var out string
	var err error
	switch action {
	case "click":
		out, err = m.abRun(ctx, e, "click", target)
	case "type":
		if ref != "" || selector != "" {
			out, err = m.abRun(ctx, e, "type", target, text)
		} else {
			out, err = m.abRun(ctx, e, "keyboard", "type", text)
		}
		if err == nil && submit {
			_, err = m.abRun(ctx, e, "press", "Enter")
		}
	default:
		return "", fmt.Errorf("unsupported interaction %q", action)
	}
	if err != nil {
		return "", err
	}
	return out, nil
}

// abHandleInteraction serves snapshot/click/type via agent-browser. ok=false
// means the caller should fall back to the built-in driver.
func (m *Manager) abHandleInteraction(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, bool) {
	url, title := m.abMeta(ctx, e)
	header := formatTabHeader(e.id, title, url)
	switch req.Action {
	case "snapshot":
		out, err := m.abSnapshot(ctx, e)
		if err != nil {
			return tools.BrowserActionResult{}, false
		}
		return tools.BrowserActionResult{Result: header + "\n\n" + out}, true
	case "click", "type":
		out, err := m.abInteract(ctx, e, req.Action, strings.TrimSpace(req.Ref), strings.TrimSpace(req.Selector), req.Text, req.Submit)
		if err != nil {
			return tools.BrowserActionResult{}, false
		}
		_ = out
		return tools.BrowserActionResult{Result: header + "\n\n" + out + "\n(Take a new snapshot if the page changed.)"}, true
	default:
		return tools.BrowserActionResult{}, false
	}
}
