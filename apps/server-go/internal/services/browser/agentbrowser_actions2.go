package browser

import (
	"context"
	"errors"
	"fmt"
	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/chromedp"
	"os"
	"strconv"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/MoeForge/moego/base64"
	"github.com/MoeForge/moego/json"
)

// abTarget resolves a kernel locator (ref or CSS selector) to the target
// string agent-browser understands: refs become @refs.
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

func (m *Manager) abSnapshotFull(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (string, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return "", err
	}
	args := []string{"snapshot", "-i", "-c"}
	if req.URLs {
		args = append(args, "-u")
	}
	if req.Depth > 0 {
		args = append(args, "-d", strconv.Itoa(req.Depth))
	}
	if req.Selector != "" {
		args = append(args, "--selector", req.Selector)
	}
	if req.Delta {
		args = append(args, "--delta")
		if req.Full {
			args = append(args, "--full")
		}
	}
	return m.abRun(ctx, e, args...)
}

func (m *Manager) abGetBox(ctx context.Context, e *tabEntry, target string) (float64, float64, float64, float64, error) {
	out, err := m.abDo(ctx, e, "get", "box", target)
	if err != nil {
		return 0, 0, 0, 0, err
	}
	vals := map[string]float64{}
	for _, line := range strings.Split(out, "\n") {
		f := strings.Fields(line)
		if len(f) == 2 {
			if v, e2 := strconv.ParseFloat(f[1], 64); e2 == nil {
				vals[strings.TrimSuffix(f[0], ":")] = v
			}
		}
	}
	if _, ok := vals["width"]; !ok {
		return 0, 0, 0, 0, fmt.Errorf("could not read the element box from agent-browser")
	}
	return vals["x"], vals["y"], vals["width"], vals["height"], nil
}

// stampedTarget resolves a semantic locator (text=/role=) to a concrete CSS
// selector by stamping the match: the element gets a data-console-target
// attribute, so native AB commands (get box, select, click) can address it.
// The stamp is cleared after use. Read-only geometry comes back in the same
// eval for drag/rightClick points.
func (m *Manager) stampedTarget(ctx context.Context, e *tabEntry, selector string) (target string, cx, cy float64, found bool, err error) {
	var script string
	if strings.HasPrefix(selector, "text=") {
		want := strings.TrimPrefix(selector, "text=")
		lit, _ := json.Marshal(want)
		script = "(() => { const want = " + string(lit) + "; const els = Array.from(document.querySelectorAll('body *')); const el = els.find(x => (x.innerText||'').trim() === want) || els.find(x => (x.innerText||'').includes(want)); if (!el) return ''; el.setAttribute('data-console-target','1'); const r = el.getBoundingClientRect(); return JSON.stringify({x:r.x+r.width/2,y:r.y+r.height/2}); })()"
	} else if role, name, ok := parseRoleLocator(selector); ok {
		rlit, _ := json.Marshal(role)
		nlit, _ := json.Marshal(name)
		script = "(() => { const role = " + string(rlit) + "; const name = " + string(nlit) + "; const els = Array.from(document.querySelectorAll('*')); const hit = els.find(x => { const r = (x.getAttribute && x.getAttribute('role')) || x.tagName.toLowerCase(); const n = (x.getAttribute && (x.getAttribute('aria-label') || '' )) || x.innerText || ''; return r === role && (!name || String(n).trim().includes(name)); }); if (!hit) return ''; hit.setAttribute('data-console-target','1'); const r = hit.getBoundingClientRect(); return JSON.stringify({x:r.x+r.width/2,y:r.y+r.height/2}); })()"
	} else {
		return abTarget("", selector), 0, 0, true, nil
	}
	out, err := m.abEval(ctx, e, script)
	if err != nil {
		return "", 0, 0, false, err
	}
	out = strings.TrimSpace(out)
	if out == "" {
		return "", 0, 0, false, nil
	}
	var pt struct {
		X float64 `json:"x"`
		Y float64 `json:"y"`
	}
	if err := json.Unmarshal([]byte(out), &pt); err != nil {
		return "", 0, 0, false, err
	}
	return "[data-console-target='1']", pt.X, pt.Y, true, nil
}

func (m *Manager) clearStamp(ctx context.Context, e *tabEntry) {
	_, _ = m.abEval(ctx, e, "document.querySelectorAll('[data-console-target]').forEach(x => x.removeAttribute('data-console-target'))")
}

// pointOf returns the viewport center of a ref/selector target, or the
// given pixels when both are set.
func (m *Manager) pointOf(ctx context.Context, e *tabEntry, ref, selector string, x, y *float64) (float64, float64, error) {
	if x != nil && y != nil {
		return *x, *y, nil
	}
	if ref != "" || !strings.HasPrefix(selector, "text=") && !strings.HasPrefix(selector, "role=") {
		bx, by, bw, bh, err := m.abGetBox(ctx, e, abTarget(ref, selector))
		if err != nil {
			return 0, 0, err
		}
		return bx + bw/2, by + bh/2, nil
	}
	target, cx, cy, found, err := m.stampedTarget(ctx, e, selector)
	defer m.clearStamp(ctx, e)
	_ = target
	if err != nil {
		return 0, 0, err
	}
	if !found {
		return 0, 0, fmt.Errorf("no element matches %s", selector)
	}
	return cx, cy, nil
}

func (m *Manager) abHover(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	args := abFindArgs("hover", req.Selector)
	if args == nil {
		if req.Ref == "" && req.Selector == "" {
			return tools.BrowserActionResult{Error: "[tab " + e.id + "] hover needs a ref from a snapshot or a selector"}, nil
		}
		args = []string{"hover", abTarget(req.Ref, req.Selector)}
	}
	out, err := m.abAct(ctx, e, args)
	if err != nil {
		return abFailResult(e, err), nil
	}
	return m.abActionResult(e, out), nil
}

func (m *Manager) abRightClick(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return abFailResult(e, err), nil
	}
	px := func(v float64) string { return strconv.Itoa(int(v + 0.5)) }
	cx, cy, err := m.pointOf(ctx, e, req.Ref, req.Selector, req.X, req.Y)
	if err != nil {
		return abFailResult(e, err), nil
	}
	for _, a := range [][]string{{"mouse", "move", px(cx), px(cy)}, {"mouse", "down", "right"}, {"mouse", "up", "right"}} {
		if _, err := m.abDo(ctx, e, a...); err != nil {
			return abFailResult(e, err), nil
		}
	}
	return m.abActionResult(e, fmt.Sprintf("Right-clicked (%s, %s).", px(cx), px(cy))), nil
}

func (m *Manager) abDrag(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return abFailResult(e, err), nil
	}
	fx, fy, err := m.pointOf(ctx, e, req.Ref, req.Selector, req.X, req.Y)
	if err != nil {
		return abFailResult(e, err), nil
	}
	tx, ty, err := m.pointOf(ctx, e, req.ToRef, req.ToSelector, req.ToX, req.ToY)
	if err != nil {
		return abFailResult(e, err), nil
	}
	return m.abDragPixels(ctx, e, fx, fy, tx, ty)
}

func (m *Manager) abDragPixels(ctx context.Context, e *tabEntry, fx, fy, tx, ty float64) (tools.BrowserActionResult, error) {
	px := func(v float64) string { return strconv.Itoa(int(v + 0.5)) }
	seq := [][]string{{"mouse", "move", px(fx), px(fy)}, {"mouse", "down"}}
	for i := 1; i < 10; i++ {
		f := float64(i) / 10
		seq = append(seq, []string{"mouse", "move", px(fx + (tx-fx)*f), px(fy + (ty-fy)*f)})
	}
	seq = append(seq, []string{"mouse", "move", px(tx), px(ty)}, []string{"mouse", "up"})
	for _, a := range seq {
		if _, err := m.abDo(ctx, e, a...); err != nil {
			return abFailResult(e, err), nil
		}
	}
	return m.abActionResult(e, fmt.Sprintf("Dragged from (%s, %s) to (%s, %s).", px(fx), px(fy), px(tx), px(ty))), nil
}

func (m *Manager) abPress(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	key := strings.TrimSpace(req.Key)
	if key == "" {
		return tools.BrowserActionResult{Error: "[tab " + e.id + "] press needs a key"}, nil
	}
	out, err := m.abAct(ctx, e, []string{"press", key})
	if err != nil {
		return abFailResult(e, err), nil
	}
	return m.abActionResult(e, out), nil
}

// abPaste dispatches a real paste event so page handlers run, then native
// inserttext when the page did not handle it. (clipboard writeText is
// unavailable on insecure contexts; the event path is the reliable one.)
func (m *Manager) abPaste(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	lit, _ := json.Marshal(req.Text)
	script := "(() => { const el = document.activeElement || document.body; const dt = new DataTransfer(); dt.setData('text/plain', " + string(lit) + "); const ev = new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true, composed: true }); el.dispatchEvent(ev); return ev.defaultPrevented ? 'handled' : 'open'; })()"
	res, err := m.abEval(ctx, e, script)
	if err != nil {
		return abFailResult(e, err), nil
	}
	if strings.TrimSpace(res) == "handled" {
		return m.abActionResult(e, "Pasted; the page handled the paste itself."), nil
	}
	if _, err := m.abDo(ctx, e, "keyboard", "inserttext", req.Text); err != nil {
		return abFailResult(e, err), nil
	}
	return m.abActionResult(e, "Pasted into the focused element."), nil
}

// abSelectCheck runs select/check/uncheck. Semantic locators resolve via a
// stamped target because find has no uncheck/select actions.
func (m *Manager) abSelectCheck(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	verb := req.Action
	target := abTarget(req.Ref, req.Selector)
	if req.Ref == "" && (strings.HasPrefix(req.Selector, "text=") || strings.HasPrefix(req.Selector, "role=")) {
		stamped, _, _, found, err := m.stampedTarget(ctx, e, req.Selector)
		defer m.clearStamp(ctx, e)
		if err != nil {
			return abFailResult(e, err), nil
		}
		if !found {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] no element matches %s", e.id, req.Selector)}, nil
		}
		target = stamped
	}
	args := []string{verb, target}
	if verb == "select" {
		args = append(args, req.Text)
	}
	out, err := m.abAct(ctx, e, args)
	if err != nil {
		return abFailResult(e, err), nil
	}
	return m.abActionResult(e, out), nil
}

// abWaitFor runs native waits for selector/text/url/networkidle and the
// captured-log waits for stable/response (no native equivalents).
func (m *Manager) abWaitFor(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return abFailResult(e, err), nil
	}
	timeoutMs := req.TimeoutMs
	if timeoutMs <= 0 {
		timeoutMs = defaultWaitTimeoutMs
	}
	if timeoutMs > maxWaitTimeoutMs {
		timeoutMs = maxWaitTimeoutMs
	}
	timeoutArg := strconv.Itoa(timeoutMs)
	deadline := time.Now().Add(time.Duration(timeoutMs) * time.Millisecond)
	netSince := int64(0)
	if e.debug != nil {
		netSince, _ = e.debug.seqs()
	}
	fail := func(msg string) tools.BrowserActionResult {
		url, title := m.refreshTabMeta(e)
		return tools.BrowserActionResult{Error: msg + "\n" + formatTabHeader(e.id, title, url)}
	}
	waitOK := func(args ...string) bool {
		_, err := m.abRun(ctx, e, args...)
		return err == nil
	}
	okAll := true
	if req.Selector != "" {
		if !waitOK("wait", req.Selector, "--timeout", timeoutArg) {
			okAll = false
		}
	}
	if okAll && req.Text != "" {
		if !waitOK("wait", "--text", req.Text, "--timeout", timeoutArg) {
			okAll = false
		}
	}
	if okAll && req.URLContains != "" {
		pattern := req.URLContains
		if !strings.Contains(pattern, "*") {
			pattern = "*" + pattern + "*"
		}
		if !waitOK("wait", "--url", pattern, "--timeout", timeoutArg) {
			okAll = false
		}
	}
	if okAll && req.WaitNetworkIdle {
		if !waitOK("wait", "--load", "networkidle", "--timeout", timeoutArg) {
			okAll = false
		}
	}
	if okAll && req.WaitResponse != "" {
		found := false
		if e.debug != nil {
			for time.Now().Before(deadline) && !found {
				if _, ok := e.debug.responseSince(netSince, strings.TrimSpace(req.WaitResponse)); ok {
					found = true
				}
				time.Sleep(150 * time.Millisecond)
			}
		}
		if !found {
			okAll = false
		}
	}
	if okAll && req.WaitStable {
		if !m.waitStable(ctx, e, deadline) {
			okAll = false
		}
	}
	if !okAll {
		msg := fmt.Sprintf("Timed out after %dms waiting for the condition", timeoutMs)
		if e.debug != nil && req.WaitNetworkIdle {
			if pend := e.debug.inflightSnapshot(""); len(pend) > 0 {
				msg += "\nStill loading: " + pendingSummary(pend)
			}
		}
		return fail(msg), nil
	}
	url, title := m.refreshTabMeta(e)
	return tools.BrowserActionResult{Result: fmt.Sprintf("Condition met\n%s", formatTabHeader(e.id, title, url))}, nil
}

func (m *Manager) waitStable(ctx context.Context, e *tabEntry, deadline time.Time) bool {
	lastSig, lastChange := "", time.Now()
	for time.Now().Before(deadline) {
		sig, err := m.abEval(ctx, e, domSigJS)
		if err == nil {
			if sig != lastSig {
				lastSig, lastChange = sig, time.Now()
			}
			if time.Since(lastChange) >= 500*time.Millisecond {
				return true
			}
		}
		time.Sleep(150 * time.Millisecond)
	}
	return false
}

const domSigJS = "(() => { const b = document.body; return b ? b.childElementCount + ':' + b.innerHTML.length + ':' + location.href : ''; })()"

func (m *Manager) abHistory(ctx context.Context, e *tabEntry, verb string) (tools.BrowserActionResult, error) {
	out, err := m.abDo(ctx, e, verb)
	if err != nil {
		return abFailResult(e, err), nil
	}
	url, title := m.refreshTabMeta(e)
	body := strings.TrimSpace(out)
	if body == "" {
		body = verb + " done."
	}
	return tools.BrowserActionResult{Result: formatTabHeader(e.id, title, url) + "\n\n" + body}, nil
}

func (m *Manager) abDiff(ctx context.Context, e *tabEntry) (tools.BrowserActionResult, error) {
	out, err := m.abDo(ctx, e, "diff", "snapshot")
	if err != nil {
		return abFailResult(e, err), nil
	}
	url, title := m.refreshTabMeta(e)
	return tools.BrowserActionResult{Result: formatTabHeader(e.id, title, url) + "\n\n" + capResult(out)}, nil
}

// abRead reads the rendered page as markdown (or an outline/filtered view).
// Selector carries the mode: "outline" or a filter substring.
func (m *Manager) abRead(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	args := []string{"read"}
	if req.Selector == "outline" {
		args = append(args, "--outline")
	} else if strings.TrimSpace(req.Selector) != "" {
		args = append(args, "--filter", req.Selector)
	}
	out, err := m.abDo(ctx, e, args...)
	if err != nil {
		return abFailResult(e, err), nil
	}
	return tools.BrowserActionResult{Result: capResult(out)}, nil
}

func (m *Manager) abEmulate(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return abFailResult(e, err), nil
	}
	applied := []string{}
	run := func(args ...string) error {
		_, err := m.abDo(ctx, e, args...)
		return err
	}
	if req.ViewportW > 0 && req.ViewportH > 0 {
		args := []string{"set", "viewport", strconv.Itoa(req.ViewportW), strconv.Itoa(req.ViewportH)}
		if req.ViewportScale > 0 {
			args = append(args, strconv.FormatFloat(req.ViewportScale, 'f', -1, 64))
		}
		if err := run(args...); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, fmt.Sprintf("viewport %dx%d", req.ViewportW, req.ViewportH))
	}
	if req.Device != "" {
		if err := run("set", "device", req.Device); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "device "+req.Device)
	}
	if req.Media != "" {
		args := []string{"set", "media"}
		for _, part := range strings.Split(req.Media, ",") {
			args = append(args, strings.TrimSpace(part))
		}
		if err := run(args...); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "media "+req.Media)
	}
	if req.HasGeo {
		if err := run("set", "geo", strconv.FormatFloat(req.GeoLat, 'f', -1, 64), strconv.FormatFloat(req.GeoLng, 'f', -1, 64)); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "geo")
	}
	if req.Offline != nil {
		state := "off"
		if *req.Offline {
			state = "on"
		}
		if err := run("set", "offline", state); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "offline "+state)
	}
	if req.Headers != "" {
		if err := run("set", "headers", req.Headers); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "headers")
	}
	if req.CredsUser != "" || req.CredsPass != "" {
		if err := run("set", "credentials", req.CredsUser, req.CredsPass); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "basic-auth credentials (not echoed)")
	}
	if len(applied) == 0 {
		return tools.BrowserActionResult{Error: "[tab " + e.id + "] emulate needs at least one of viewport, device, media, geo, offline, headers or credentials"}, nil
	}
	url, title := m.refreshTabMeta(e)
	return tools.BrowserActionResult{Result: formatTabHeader(e.id, title, url) + "\n\nEmulated: " + strings.Join(applied, ", ") + "."}, nil
}

func (m *Manager) abPdf(ctx context.Context, e *tabEntry) (tools.BrowserActionResult, error) {
	f, err := os.CreateTemp("", "console-ab-pdf-*.pdf")
	if err != nil {
		return abFailResult(e, err), nil
	}
	path := f.Name()
	_ = f.Close()
	defer os.Remove(path)
	if _, err := m.abDo(ctx, e, "pdf", path); err != nil {
		return abFailResult(e, err), nil
	}
	data, err := os.ReadFile(path)
	if err != nil {
		return abFailResult(e, err), nil
	}
	url, title := m.refreshTabMeta(e)
	return tools.BrowserActionResult{
		Result:      formatTabHeader(e.id, title, url) + "\n\nPDF attached (" + strconv.Itoa(len(data)) + " bytes).",
		ImageBase64: base64.StdEncoding.EncodeToString(data), ImageMime: "application/pdf",
	}, nil
}

func (m *Manager) abUpload(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if len(req.Files) == 0 {
		return tools.BrowserActionResult{Error: "[tab " + e.id + "] upload needs at least one file path"}, nil
	}
	target := abTarget(req.Ref, req.Selector)
	args := append([]string{"upload", target}, req.Files...)
	out, err := m.abDo(ctx, e, args...)
	if err != nil {
		return abFailResult(e, err), nil
	}
	return m.abActionResult(e, out), nil
}

func (m *Manager) abScreenshot2(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return abFailResult(e, err), nil
	}
	f, err := os.CreateTemp("", "console-ab-shot-*.png")
	if err != nil {
		return abFailResult(e, err), nil
	}
	path := f.Name()
	_ = f.Close()
	defer os.Remove(path)
	args := []string{"screenshot"}
	if req.FullPage {
		args = append(args, "--full")
	}
	if req.Annotate && req.ShotSelector == "" && req.Clip == nil {
		args = append(args, "--annotate")
	}
	if req.IfChanged {
		args = append(args, "--if-changed")
	}
	if req.ShotSelector != "" && req.Clip == nil {
		args = append(args, req.ShotSelector)
	}
	args = append(args, path)
	out, err := m.abRun(ctx, e, args...)
	if err != nil {
		return abFailResult(e, err), nil
	}
	if req.IfChanged && (strings.Contains(out, "unchanged") || strings.Contains(out, "no change")) {
		url, title := m.refreshTabMeta(e)
		return tools.BrowserActionResult{Result: formatTabHeader(e.id, title, url) + "\n\nScreenshot unchanged since the last capture."}, nil
	}
	data, err := os.ReadFile(path)
	if err != nil || len(data) == 0 {
		return abFailResult(e, fmt.Errorf("screenshot produced no image")), nil
	}
	legend := ""
	if req.Annotate {
		if i := strings.Index(out, "[1]"); i >= 0 {
			legend = "\n" + strings.TrimSpace(out[i:])
		}
	}
	url, title := m.refreshTabMeta(e)
	return tools.BrowserActionResult{
		Result:      formatTabHeader(e.id, title, url) + "\n\nScreenshot attached." + legend,
		ImageBase64: base64.StdEncoding.EncodeToString(data), ImageMime: "image/png",
	}, nil
}

// abLocate resolves a locator to the driver-shaped locate JSON the kernel
// reads (label/disabled/rect/clamped). Disabled comes from a read-only
// eval; the rect from Agent Browser get box on plain targets, or the
// stamped geometry for semantic locators.
func (m *Manager) abLocate(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	selector := strings.TrimSpace(req.Selector)
	ref := strings.TrimSpace(req.Ref)
	if ref == "" && selector == "" {
		return tools.BrowserActionResult{Error: "[tab " + e.id + "] locate needs a selector or ref"}, nil
	}
	target := abTarget(ref, selector)
	var bx, by, bw, bh float64
	var boxErr error
	if ref == "" && (strings.HasPrefix(selector, "text=") || strings.HasPrefix(selector, "role=")) {
		stamped, cx, cy, found, err := m.stampedTarget(ctx, e, selector)
		defer m.clearStamp(ctx, e)
		if err != nil {
			return abFailResult(e, err), nil
		}
		if !found {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] No visible match for selector: %s", e.id, selector)}, nil
		}
		bx, by, bw, bh, boxErr = cx, cy, 0, 0, nil
		_ = stamped
	} else {
		bx, by, bw, bh, boxErr = m.abGetBox(ctx, e, target)
	}
	label := target
	disabled := false
	if boxErr == nil {
		if d, lerr := m.elementDisabled(ctx, e, target, selector); lerr == nil {
			disabled = d
		}
	}
	rect := map[string]any{"x": bx, "y": by, "width": bw, "height": bh}
	payload := map[string]any{"label": label, "disabled": disabled, "rect": rect}
	raw, _ := json.Marshal(payload)
	return tools.BrowserActionResult{Result: string(raw)}, nil
}

func (m *Manager) elementDisabled(ctx context.Context, e *tabEntry, target, selector string) (bool, error) {
	lit, _ := json.Marshal(target)
	script := "(() => { const el = document.querySelector(" + string(lit) + "); if (!el) return false; return !!(el.disabled || el.getAttribute('aria-disabled') === 'true'); })()"
	out, err := m.abEval(ctx, e, script)
	if err != nil {
		return false, err
	}
	return strings.TrimSpace(out) == "true", nil
}

// pendingSummary names up to a few in-flight requests for a timeout message.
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

func clipScreenshot(c context.Context, t *chromedp.Target, clip *tools.BrowserClip) ([]byte, error) {
	res, err := cdp.Call(c, t, page.CaptureScreenshot, page.CaptureScreenshotParams{
		Clip: &page.Viewport{X: clip.X, Y: clip.Y, Width: clip.Width, Height: clip.Height, Scale: 1},
	})
	if err != nil {
		return nil, err
	}
	return res.Data, nil
}
