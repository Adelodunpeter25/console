package browser

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/MoeForge/moego/json"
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
// bounded timeout. It returns the command's result alone; warnings go to
// stderr and would otherwise end up inside page text. A failure returns both,
// since that is where the reason is.
func (m *Manager) abRun(ctx context.Context, e *tabEntry, args ...string) (string, error) {
	out, warnings, err := m.abExec(ctx, e, args...)
	if err != nil {
		return warnings + out, err
	}
	return out, nil
}

func (m *Manager) abExec(ctx context.Context, e *tabEntry, args ...string) (stdout, stderr string, err error) {
	bin := AgentBrowserPath()
	if bin == "" {
		return "", "", fmt.Errorf("agent-browser not installed")
	}
	if e.cdpPort <= 0 {
		return "", "", fmt.Errorf("tab has no CDP port")
	}
	full := append([]string{"--cdp", fmt.Sprint(e.cdpPort), "--session", abSession(e)}, args...)
	runCtx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	cmd := exec.CommandContext(runCtx, bin, full...)
	cmd.Env = append(os.Environ(), "AGENT_BROWSER_PIN_TAB=1", "AGENT_BROWSER_NO_VERSION_CHECK=1")
	var out, warnings bytes.Buffer
	cmd.Stdout = &out
	cmd.Stderr = &warnings
	if err := cmd.Run(); err != nil {
		return out.String(), warnings.String(), fmt.Errorf("agent-browser %s: %w", strings.Join(args, " "), err)
	}
	return out.String(), warnings.String(), nil
}

// abEnsureBound attaches this tab's agent-browser session to the tab's own
// CDP target (tab <targetId>) exactly once. Without the explicit switch a
// pinned session opens a fresh tab instead of adopting ours, and every
// later command would act on that stray tab while the driver reads ours.
func (m *Manager) abEnsureBound(ctx context.Context, e *tabEntry) error {
	e.abMu.Lock()
	defer e.abMu.Unlock()
	if e.abBound {
		return nil
	}
	if e.abTargetID == "" {
		return fmt.Errorf("tab %s has no CDP target id to bind", e.id)
	}
	if _, err := m.abRun(ctx, e, "tab", e.abTargetID); err != nil {
		return err
	}
	e.abBound = true
	return nil
}

// abCloseSession closes one tab's agent-browser session. Closing the
// session never closes the Chromium we own.
func (m *Manager) abCloseSession(ctx context.Context, e *tabEntry) {
	if AgentBrowserPath() == "" || e.cdpPort <= 0 {
		return
	}
	e.abMu.Lock()
	e.abBound = false
	e.abMu.Unlock()
	_, _ = m.abRun(ctx, e, "close")
}

// abMeta refreshes a tab's cached url/title from agent-browser.
func (m *Manager) abMeta(ctx context.Context, e *tabEntry) (string, string) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return e.url, e.title
	}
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
func (m *Manager) abSnapshot(ctx context.Context, e *tabEntry, selector string) (string, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return "", err
	}
	args := []string{"snapshot", "-i"}
	if selector != "" {
		args = append(args, "--selector", selector)
	}
	return m.abRun(ctx, e, args...)
}

// abEval runs JavaScript and returns the stringified result via the driver
// eval op semantics: functions are called, promises awaited, values capped.
// agent-browser eval prints the value; on failure it errors.
func (m *Manager) abEval(ctx context.Context, e *tabEntry, script string) (string, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return "", err
	}
	out, err := m.abRun(ctx, e, "eval", script)
	if err != nil {
		if s := strings.TrimSpace(out); s != "" {
			return "", fmt.Errorf("%s: %w", s, err)
		}
		return "", err
	}
	v := strings.TrimSpace(out)
	// agent-browser may JSON-encode a string result; the driver returns
	// strings raw, so unquote a fully-quoted result to match.
	if strings.HasPrefix(v, "\"") {
		var unq string
		if jsonErr := json.Unmarshal([]byte(v), &unq); jsonErr == nil {
			return unq, nil
		}
	}
	return v, nil
}

// abNavigate opens a URL in the tab's pinned session.
func (m *Manager) abNavigate(ctx context.Context, e *tabEntry, url string) error {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return err
	}
	if out, err := m.abRun(ctx, e, "open", url); err != nil {
		return fmt.Errorf("%w: %s", err, strings.TrimSpace(out))
	}
	return nil
}

// abInteract performs click/type against a ref or selector.
func (m *Manager) abInteract(ctx context.Context, e *tabEntry, action, ref, selector, text string, submit bool) (string, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return "", fmt.Errorf("%w: %v", errAbNotActed, err)
	}
	// agent-browser does not understand the kernel's role= locators and can
	// report success after typing somewhere else; the driver resolves them.
	if ref == "" && (strings.HasPrefix(selector, "role=") || (action == "type" && strings.HasPrefix(selector, "text="))) {
		return "", fmt.Errorf("%w: unsupported locator", errAbNotActed)
	}
	target := ref
	if target != "" && !strings.HasPrefix(target, "@") {
		target = "@" + target
	}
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
		if strings.HasPrefix(selector, "text=") && ref == "" {
			out, err = m.abRun(ctx, e, "find", "text", strings.TrimPrefix(selector, "text="), "click")
			break
		}
		out, err = m.abRun(ctx, e, "click", target)
	case "type":
		if ref != "" || selector != "" {
			var warnings string
			out, warnings, err = m.abExec(ctx, e, "fill", target, text)
			out = warnings + out
		} else {
			out, err = m.abRun(ctx, e, "keyboard", "type", text)
		}
		if err == nil && submit {
			if pressOut, pressErr := m.abRun(ctx, e, "press", "Enter"); pressErr != nil {
				return "", fmt.Errorf("typed the text but could not press Enter: %s: %w", strings.TrimSpace(pressOut), pressErr)
			}
		}
	default:
		return "", fmt.Errorf("unsupported interaction %q", action)
	}
	if err != nil {
		return "", abActionError(out, err)
	}
	return out, nil
}

// errAbNotActed marks a failure that happened before agent-browser touched the
// page, so running the action on the other backend cannot repeat it.
var errAbNotActed = errors.New("agent-browser did not act")

const mayHaveActed = " (the action may already have taken effect; check the page before retrying)"

var abNotActedMessages = []string{
	"Element not found", "No element found", "Unknown ref", "is not visible", "is disabled",
	"read_only", "not_editable", "outside the viewport",
}

// abActionError turns a failed click/type into its message, marked with
// errAbNotActed when agent-browser says the page was not touched.
func abActionError(out string, err error) error {
	if i := strings.Index(out, "✗"); i >= 0 {
		out = out[i+len("✗"):]
	}
	line, _, _ := strings.Cut(strings.TrimSpace(out), "\n")
	for _, msg := range abNotActedMessages {
		if strings.Contains(line, msg) {
			return fmt.Errorf("%w: %s", errAbNotActed, line)
		}
	}
	if line == "" {
		return err
	}
	return errors.New(line)
}

func (e *tabEntry) setDriverRefs(v bool) {
	e.abMu.Lock()
	defer e.abMu.Unlock()
	e.driverRefs = v
}

func (e *tabEntry) hasDriverRefs() bool {
	e.abMu.Lock()
	defer e.abMu.Unlock()
	return e.driverRefs
}

// abHandleInteraction serves snapshot/click/type via agent-browser. ok=false
// means the caller should run the built-in driver; for click and type that is
// only when agent-browser certainly did nothing.
func (m *Manager) abHandleInteraction(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, bool) {
	ref := strings.TrimSpace(req.Ref)
	if req.Action != "snapshot" && ref != "" && e.hasDriverRefs() {
		return tools.BrowserActionResult{}, false
	}
	url, title := m.abMeta(ctx, e)
	header := formatTabHeader(e.id, title, url)
	switch req.Action {
	case "snapshot":
		out, err := m.abSnapshot(ctx, e, strings.TrimSpace(req.Selector))
		if err != nil {
			return tools.BrowserActionResult{}, false
		}
		e.setDriverRefs(false)
		return tools.BrowserActionResult{Result: header + "\n\n" + out}, true
	case "click", "type":
		out, err := m.abInteract(ctx, e, req.Action, ref, strings.TrimSpace(req.Selector), req.Text, req.Submit)
		if errors.Is(err, errAbNotActed) {
			if ref == "" {
				return tools.BrowserActionResult{}, false
			}
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v. Take a new snapshot and use a fresh ref.", e.id, err)}, true
		}
		if err != nil {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v%s", e.id, err, mayHaveActed)}, true
		}
		res := tools.BrowserActionResult{Result: header + "\n\n" + out + "\n(Take a new snapshot if the page changed.)"}
		if strings.Contains(out, "effect_not_observed") {
			res.Notes = append(res.Notes, "The field did not change after typing; it may be read-only. Check its value before continuing.")
		}
		return res, true
	default:
		return tools.BrowserActionResult{}, false
	}
}
