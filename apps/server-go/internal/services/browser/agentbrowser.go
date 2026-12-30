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

// agent-browser (Vercel) is the required page engine: page actions ride it
// over CDP against the Chromium this manager already owns, so profile,
// lifetime, and the live screencast stay ours. When it is absent every
// page action fails with install instructions for the user to relay. The
// built-in driver.js fallback was removed; only ownership plumbing (tabs,
// screencast, dialogs, debug capture) remains ours.

const missingABError = "Agent Browser is not installed on this server, so the browser cannot be used. Tell the user to install it: Settings → Integrations → Agent Browser (or run: bun add -g agent-browser, or npm install -g agent-browser --prefix ~/.local). See https://agent-browser.dev — then retry."

var (
	abMu       sync.Mutex
	abPath     string
	abResolved bool
)

// AgentBrowserPath resolves the agent-browser CLI: $AGENT_BROWSER_BIN, then
// PATH, then the managed integrations bin dir. Empty means not installed.
func AgentBrowserPath() string {
	abMu.Lock()
	defer abMu.Unlock()
	if abResolved {
		return abPath
	}
	abResolved = true
	if p := strings.TrimSpace(os.Getenv("AGENT_BROWSER_BIN")); p != "" {
		if _, err := os.Stat(p); err == nil {
			abPath = p
			return abPath
		}
	}
	if p, err := exec.LookPath("agent-browser"); err == nil {
		abPath = p
		return abPath
	}
	candidate := filepath.Join(userBinDir(), "agent-browser")
	if _, err := os.Stat(candidate); err == nil {
		abPath = candidate
	}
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
		return "", "", fmt.Errorf("%s", missingABError)
	}
	if e.cdpPort <= 0 {
		return "", "", fmt.Errorf("tab has no CDP port")
	}
	full := append([]string{"--cdp", fmt.Sprint(e.cdpPort), "--session", abSession(e)}, args...)
	timeout := 30 * time.Second
	if len(args) > 0 && args[0] == "wait" {
		// A wait may legitimately run up to its 60s budget; give the
		// CLI room past it instead of killing it at the default 30s.
		timeout = 75 * time.Second
	}
	runCtx, cancel := context.WithTimeout(ctx, timeout)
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

// abSnapshot returns agent-browser's accessibility snapshot text (interactive
// + compact by default; urls/depth/delta ride the request fields).
func (m *Manager) abSnapshot(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (string, error) {
	return m.abSnapshotFull(ctx, e, req)
}

// abEval runs JavaScript and returns the stringified result via the driver
// eval op semantics: functions are called, promises awaited, values capped.
// agent-browser eval prints the value; on failure it errors. (Result
// semantics mirror the old driver eval op: promises awaited, capped by caller.)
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
	// Semantic locators are native now: role= goes through find role,
	// text= through find text. Only fill-by-text stays unsupported (find
	// has no text-fill that is safe to guess at), so it reports not-acted
	// for a clean error instead of typing somewhere else.
	if ref == "" && action == "type" && strings.HasPrefix(selector, "text=") {
		if action == "click" {
			// unreachable guard, kept for clarity
		}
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
		if ref == "" {
			if fargs := abFindArgs("click", selector); fargs != nil {
				out, err = m.abAct(ctx, e, fargs)
				break
			}
		}
		if args := m.abObserveArgs(action, target, text); args != nil {
			observed, notActed, obsErr := m.runObserved(ctx, e, args, action)
			if obsErr == nil {
				out = observed
				break
			}
			if !notActed {
				return "", obsErr
			}
			// Certainly did not act: fall through to the plain run once.
		}
		out, err = m.abRun(ctx, e, "click", target)
	case "type":
		if ref == "" {
			if role, name, ok := parseRoleLocator(selector); ok {
				fargs := []string{"find", "role", role, "fill", text}
				if name != "" {
					fargs = append(fargs, "--name", name)
				}
				out, err = m.abAct(ctx, e, fargs)
				if err == nil && submit {
					if pressOut, pressErr := m.abRun(ctx, e, "press", "Enter"); pressErr != nil {
						return "", fmt.Errorf("typed the text but could not press Enter: %s: %w", strings.TrimSpace(pressOut), pressErr)
					}
				}
				break
			}
		}
		if ref != "" || selector != "" {
			if args := m.abObserveArgs(action, target, text); args != nil {
				observed, notActed, obsErr := m.runObserved(ctx, e, args, action)
				if obsErr == nil {
					out = observed
				} else if !notActed {
					return "", obsErr
				} else {
					var warnings string
					out, warnings, err = m.abExec(ctx, e, "fill", target, text)
					out = warnings + out
				}
			} else {
				var warnings string
				out, warnings, err = m.abExec(ctx, e, "fill", target, text)
				out = warnings + out
			}
		} else {
			out, err = m.abRun(ctx, e, "keyboard", "type", text)
		}
		if err == nil && submit && out != "" {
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

// abHandleInteraction serves snapshot/click/type via agent-browser. ok=false
// means the caller should report the error (no second backend remains).
func (m *Manager) abHandleInteraction(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, bool) {
	ref := strings.TrimSpace(req.Ref)
	url, title := m.refreshTabMeta(e)
	header := formatTabHeader(e.id, title, url)
	switch req.Action {
	case "snapshot":
		out, err := m.abSnapshot(ctx, e, req)
		if err != nil {
			return tools.BrowserActionResult{}, false
		}
		return tools.BrowserActionResult{Result: header + "\n\n" + capResult(out)}, true
	case "click", "type":
		out, err := m.abInteract(ctx, e, req.Action, ref, strings.TrimSpace(req.Selector), req.Text, req.Submit)
		if errors.Is(err, errAbNotActed) {
			if ref == "" && req.Action == "snapshot" {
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

// abObserveSupported probes the installed CLI once for --observe. Older
// versions reject unknown flags, so support is a runtime property, not
// an assumption. False on any probe failure: callers then run plain.
var (
	abObserveOnce sync.Once
	abObserveOK   bool
)

func abObserveSupported() bool {
	abObserveOnce.Do(func() {
		bin := AgentBrowserPath()
		if bin == "" {
			return
		}
		ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		out, err := exec.CommandContext(ctx, bin, "--help").Output()
		if err != nil {
			return
		}
		abObserveOK = strings.Contains(string(out), "--observe")
	})
	return abObserveOK
}

// abObservation is the subset of agent-browser --json output we surface:
// the page delta after an action plus its network/error signals.
type abObservation struct {
	Snapshot struct {
		Kind string `json:"kind"`
		Tree string `json:"tree"`
	} `json:"snapshot"`
	Network struct {
		Settled    bool     `json:"settled"`
		WaitedMs   int64    `json:"waitedMs"`
		Requests   int      `json:"requests"`
		Pending    []string `json:"pending"`
		Failed     []string `json:"failed"`
		PageErrors []string `json:"pageErrors"`
	} `json:"network"`
}

// parseAbObservation extracts the observation from a --json reply. Any
// shape surprise yields ok=false: the plain action result is kept.
func parseAbObservation(raw string) (abObservation, bool) {
	var env struct {
		Data struct {
			Observation *abObservation `json:"observation"`
		} `json:"data"`
	}
	if err := json.Unmarshal([]byte(raw), &env); err != nil || env.Data.Observation == nil {
		return abObservation{}, false
	}
	return *env.Data.Observation, true
}

// observationText renders the delta and signals as result text. An
// unchanged snapshot contributes nothing (no fake deltas); incomplete
// settling is reported as incomplete, never as idle.
func observationText(obs abObservation) string {
	var b strings.Builder
	if obs.Snapshot.Kind != "" && obs.Snapshot.Kind != "unchanged" && strings.TrimSpace(obs.Snapshot.Tree) != "" {
		b.WriteString("\nChanged:\n" + strings.TrimSpace(obs.Snapshot.Tree))
	}
	net := obs.Network
	for _, f := range net.Failed {
		b.WriteString("\nnetwork: failed " + clip(f, 300))
	}
	for _, p := range net.PageErrors {
		b.WriteString("\npage error: " + clip(p, 300))
	}
	if len(net.Pending) > 0 {
		b.WriteString(fmt.Sprintf("\nnetwork: still loading (%d pending)", len(net.Pending)))
	} else if !net.Settled && net.Requests >= 0 {
		b.WriteString("\nnetwork: settle incomplete")
	}
	return b.String()
}

// abObserveArgs decides the one-shot observed invocation for click/fill.
// Returns nil when observed mode does not apply (unsupported CLI, or a
// locator form observe cannot carry).
func (m *Manager) abObserveArgs(action, target, text string) []string {
	if !abObserveSupported() {
		return nil
	}
	switch action {
	case "click":
		return []string{"click", target, "--observe", "--json"}
	case "type":
		return []string{"fill", target, text, "--observe", "--json"}
	}
	return nil
}

// runObserved executes args once. On success it returns the plain
// result text with any observation appended. On failure it reports
// whether the action certainly did not run (safe to retry plain).
func (m *Manager) runObserved(ctx context.Context, e *tabEntry, args []string, action string) (string, bool, error) {
	out, err := m.abRun(ctx, e, args...)
	if err != nil {
		mapped := abActionError(out, err)
		return "", errors.Is(mapped, errAbNotActed), mapped
	}
	result := "Done"
	if obs, ok := parseAbObservation(out); ok {
		if extra := observationText(obs); extra != "" {
			result += extra
		}
	}
	return result, false, nil
}
