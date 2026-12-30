package browser

// Shared Agent Browser plumbing: locator resolution, observed runs,
// result shaping, and small helpers every action file uses. Page actions
// themselves live in agentbrowser_page.go (reading), agentbrowser_interact.go
// (pointer/keys/forms), and agentbrowser_capture.go (screenshot/pdf/emulate).
// All run through abEval/abRun, which bind the session to the tab's CDP target.

import (
	"context"
	"errors"
	"fmt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/MoeForge/moego/json"
	"strings"
)

func capResult(s string) string {
	if len(s) > 30000 {
		return strings.ToValidUTF8(s[:30000], "") + "\n...[truncated: " + fmt.Sprint(len(s)) + " chars total]"
	}
	return s
}

// abGetContent mirrors the driver's content op: whole-page innerText, or the
// first 20 matches' text for a selector.

func abTarget(ref, selector string) string {
	if ref != "" {
		if strings.HasPrefix(ref, "@") {
			return ref
		}
		return "@" + ref
	}
	return selector
}

// parseRoleLocator splits the wire encoding role=<r>[name=<json>] (built by
// browseruse.encodeRoleLocator) into find arguments.

func parseRoleLocator(selector string) (role, name string, ok bool) {
	if !strings.HasPrefix(selector, "role=") {
		return "", "", false
	}
	rest := strings.TrimPrefix(selector, "role=")
	if i := strings.Index(rest, "[name="); i >= 0 {
		role = rest[:i]
		raw := strings.TrimSuffix(strings.TrimPrefix(rest[i:], "[name="), "]")
		var n string
		if err := json.Unmarshal([]byte(raw), &n); err == nil {
			name = n
		} else {
			name = raw
		}
	} else {
		role = rest
	}
	return role, name, role != ""
}

// abFindArgs builds a find command for a text=/role= locator, or nil when
// the selector is a plain CSS selector / ref acted on directly.

func abFindArgs(action, selector string) []string {
	if strings.HasPrefix(selector, "text=") {
		return []string{"find", "text", strings.TrimPrefix(selector, "text="), action}
	}
	if role, name, ok := parseRoleLocator(selector); ok {
		args := []string{"find", "role", role, action}
		if name != "" {
			args = append(args, "--name", name)
		}
		return args
	}
	return nil
}

// runObservedArgs runs args with --observe --json when the CLI supports it.
// attempted=false means observe unsupported (caller runs plain). On error
// the returned error wraps errAbNotActed only when AB certainly did nothing.

func (m *Manager) runObservedArgs(ctx context.Context, e *tabEntry, args []string) (string, bool, error) {
	if !abObserveSupported() {
		return "", false, nil
	}
	full := append(append([]string{}, args...), "--observe", "--json")
	out, err := m.abRun(ctx, e, full...)
	if err != nil {
		return "", true, abActionError(out, err)
	}
	result := "Done"
	if obs, ok := parseAbObservation(out); ok {
		if extra := observationText(obs); extra != "" {
			result += extra
		}
	}
	return result, true, nil
}

// abAct runs one mutation, observed when supported. A certainly-not-acted
// observed failure retries once plain; anything else is reported once.

func (m *Manager) abAct(ctx context.Context, e *tabEntry, args []string) (string, error) {
	if observed, attempted, oerr := m.runObservedArgs(ctx, e, args); attempted {
		if oerr == nil {
			return observed, nil
		}
		if !errors.Is(oerr, errAbNotActed) {
			return "", oerr
		}
	}
	out, err := m.abRun(ctx, e, args...)
	if err != nil {
		return "", abActionError(out, err)
	}
	return out, nil
}

// abDo binds the session, runs args, and maps failures to action errors.

func (m *Manager) abDo(ctx context.Context, e *tabEntry, args ...string) (string, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return "", err
	}
	out, err := m.abRun(ctx, e, args...)
	if err != nil {
		return "", abActionError(out, err)
	}
	return out, nil
}

func abFailResult(e *tabEntry, err error) tools.BrowserActionResult {
	if errors.Is(err, errAbNotActed) {
		return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v. Take a new snapshot and use a fresh ref.", e.id, err)}
	}
	return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v%s", e.id, err, mayHaveActed)}
}

func (m *Manager) abActionResult(e *tabEntry, out string) tools.BrowserActionResult {
	if strings.TrimSpace(out) == "" {
		out = "Done"
	}
	url, title := m.refreshTabMeta(e)
	res := tools.BrowserActionResult{Result: formatTabHeader(e.id, title, url) + "\n\n" + out + "\n(Take a new snapshot if the page changed.)"}
	if strings.Contains(out, "effect_not_observed") {
		res.Notes = append(res.Notes, "The field did not change after typing; it may be read-only. Check its value before continuing.")
	}
	return res
}

const domSigJS = "(() => { const b = document.body; return b ? b.childElementCount + ':' + b.innerHTML.length + ':' + location.href : ''; })()"

func pendingSummary(pending []netEntry) string {
	n := len(pending)
	if n > 3 {
		n = 3
	}
	parts := make([]string, 0, n)
	for _, e := range pending[:n] {
		parts = append(parts, fmt.Sprintf("%s %s", e.Method, e.URL))
	}
	s := strings.Join(parts, ", ")
	if len(pending) > 3 {
		s += fmt.Sprintf(" (+%d more)", len(pending)-3)
	}
	return s
}
