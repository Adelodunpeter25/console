package browser

// Agent Browser page reading: content, query, extract, scroll, snapshot,
// locate, waits, history, markdown read, and snapshot diff. Mirrors the old
// driver op semantics (same result text/shape) so the kernel sees no change.

import (
	"context"
	"fmt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/MoeForge/moego/json"
	"github.com/chromedp/chromedp"
	"strconv"
	"strings"
	"time"
)

func (m *Manager) abGetContent(ctx context.Context, e *tabEntry, selector string) (string, error) {
	lit, _ := json.Marshal(selector)
	script := fmt.Sprintf(`(() => {
		const sel = %s;
		if (!sel) return document.body ? document.body.innerText : '';
		let elements;
		try { elements = Array.from(document.querySelectorAll(sel)); } catch (err) { return 'Invalid selector: ' + err.message; }
		if (!elements.length) return 'No match for selector: ' + sel;
		const out = elements.slice(0, 20).map((el, i) => '[' + i + '] ' + (el.innerText || el.textContent || '').trim());
		if (elements.length > 20) out.push('...(' + elements.length + ' matches total, showing 20)');
		return out.join('\n\n');
	})()`, string(lit))
	val, err := m.abEval(ctx, e, script)
	if err != nil {
		return "", err
	}
	return capResult(val), nil
}

// abQuery mirrors the driver's query op: up to 30 visible matches as
// {selector, count, items}, or the driver's plain no-match text.

func (m *Manager) abQuery(ctx context.Context, e *tabEntry, selector string) (string, error) {
	lit, _ := json.Marshal(selector)
	script := fmt.Sprintf(`(() => {
		const sel = %s;
		if (!sel) return 'Missing selector for query.';
		let elements;
		try { elements = Array.from(document.querySelectorAll(sel)); } catch (err) { return 'Invalid selector: ' + err.message; }
		if (!elements.length) return 'No match for selector: ' + sel;
		const vis = (el) => {
			if (!el.getClientRects || !el.getClientRects().length) return false;
			const cs = getComputedStyle(el);
			return cs.display !== 'none' && cs.visibility !== 'hidden';
		};
		const norm = (v) => (v || '').replace(/\s+/g, ' ').trim();
		const items = [];
		let visibleCount = 0;
		for (const el of elements) {
			if (!vis(el)) continue;
			visibleCount++;
			if (items.length >= 30) continue;
			const item = { tag: (el.tagName || '').toLowerCase() };
			const role = el.getAttribute ? el.getAttribute('role') : null;
			if (role) item.role = role;
			const text = norm(el.innerText || el.textContent || '').slice(0, 200);
			if (text) item.text = text;
			const name = el.getAttribute ? (el.getAttribute('aria-label') || '') : '';
			if (name) item.name = name.slice(0, 100);
			let href = el.getAttribute ? el.getAttribute('href') : null;
			if (!href && el.querySelector) { const a = el.querySelector('a[href]'); if (a) href = a.href; }
			if (href) item.href = String(href).slice(0, 300);
			const img = el.querySelector ? el.querySelector('img[src]') : null;
			const src = img ? (img.currentSrc || img.src) : (el.currentSrc || el.src || '');
			if (src) item.src = String(src).slice(0, 300);
			if (item.tag === 'input' || item.tag === 'textarea' || item.tag === 'select') {
				const v = String(el.value || '').slice(0, 120);
				if (v) item.value = v;
				if (item.tag === 'input' && typeof el.checked === 'boolean') item.checked = el.checked;
			}
			items.push(item);
		}
		if (!items.length) return 'No visible match for selector: ' + sel;
		const payload = { selector: sel, count: visibleCount, items };
		if (visibleCount > items.length) payload.truncated = true;
		return JSON.stringify(payload);
	})()`, string(lit))
	val, err := m.abEval(ctx, e, script)
	if err != nil {
		return "", err
	}
	return capResult(val), nil
}

const abExtractJS = `(() => {
	const spec = JSON.parse(%s);
	const norm = (v) => (v || '').replace(/\s+/g, ' ').trim();
	const vis = (el) => {
		if (!el.getClientRects || !el.getClientRects().length) return false;
		const cs = getComputedStyle(el);
		if (cs.display === 'none' || cs.visibility === 'hidden') return false;
		let n = el;
		while (n && n.nodeType === 1) {
			const s = getComputedStyle(n);
			if (s.display === 'none' || s.visibility === 'hidden') return false;
			if (n.getAttribute && n.getAttribute('aria-hidden') === 'true') return false;
			n = n.parentElement;
		}
		return true;
	};
	const scopeRoot = () => {
		if (!spec.scope || !String(spec.scope).trim()) return document.body;
		for (const part of String(spec.scope).split(',')) {
			const sel = part.trim();
			if (!sel) continue;
			let matches;
			try { matches = Array.from(document.querySelectorAll(sel)); }
			catch (err) { throw new Error('Invalid scope selector: ' + err.message); }
			for (const el of matches) if (vis(el)) return el;
		}
		return null;
	};
	let root;
	try { root = scopeRoot(); } catch (err) { return JSON.stringify({ error: err.message }); }
	if (!root) return JSON.stringify({ error: 'No visible match for scope: ' + spec.scope });
	let rows;
	if (spec.items) {
		try { rows = Array.from(root.querySelectorAll(spec.items)); }
		catch (err) { return JSON.stringify({ error: 'Invalid items selector: ' + err.message }); }
	} else { rows = [root]; }
	const fieldSpecs = spec.fields && typeof spec.fields === 'object' ? Object.entries(spec.fields) : [];
	if (fieldSpecs.length > 16) return JSON.stringify({ error: 'Too many fields (max 16).' });
	const limit = Math.min(Number(spec.limit) > 0 ? Number(spec.limit) : 30, 200);
	const items = [];
	let size = 0;
	let truncated = false;
	let scanned = 0;
	let sigCount = 0;
	let sigFirst = '';
	let sigLast = '';
	for (const el of rows) {
		if (!vis(el)) continue;
		if (!sigCount) sigFirst = norm(el.innerText || el.textContent || '');
		sigLast = norm(el.innerText || el.textContent || '');
		sigCount++;
		if (scanned >= 2000 || items.length >= limit || truncated) break;
		scanned++;
		const row = {};
		let bad = null;
		for (const pair of fieldSpecs) {
			const name = pair[0];
			const rawSpec = pair[1];
			const fs = typeof rawSpec === 'string' ? { selector: rawSpec } : rawSpec;
			if (!fs || typeof fs !== 'object' || !fs.selector) { row[name] = null; continue; }
			let nodes;
			try {
				nodes = Array.from(el.querySelectorAll(fs.selector));
				if (el.matches && el.matches(fs.selector)) nodes.unshift(el);
			} catch (err) { bad = 'Invalid selector for field ' + name + ': ' + err.message; break; }
			if (fs.all) {
				const values = [];
				for (const node of nodes) {
					const v = fs.attribute ? (node.getAttribute(fs.attribute) || '') : norm(node.innerText || node.textContent || '');
					if (v !== '') values.push(fs.attribute ? String(v).trim() : v);
				}
				row[name] = values;
				continue;
			}
			const node = nodes.find((c) => vis(c)) || nodes[0] || null;
			if (!node) { row[name] = null; continue; }
			let value = null;
			if (fs.attribute) {
				const raw = node.getAttribute(fs.attribute);
				if (raw != null) value = fs.trim === false ? raw : raw.trim();
			} else {
				value = norm(node.innerText || node.textContent || '');
			}
			row[name] = value === null || value === '' ? null : value;
		}
		if (bad) return JSON.stringify({ error: bad });
		const rowJson = JSON.stringify(row);
		if (size + rowJson.length > 200000) { truncated = true; break; }
		items.push(row);
		size += rowJson.length;
	}
	const payload = { count: items.length, items };
	if (truncated) payload.truncated = true;
	payload.sig = sigCount + ':' + sigFirst + '|' + sigLast;
	return JSON.stringify(payload);
})()`

func (m *Manager) abExtract(ctx context.Context, e *tabEntry, specText string) (string, error) {
	var spec map[string]any
	if err := json.Unmarshal([]byte(specText), &spec); err != nil || spec == nil {
		return "", fmt.Errorf("invalid extract spec: %v", err)
	}
	lit, _ := json.Marshal(specText)
	script := fmt.Sprintf(abExtractJS, string(lit))
	if spec["waitForNew"] == true {
		waitMs := 8000
		if v, ok := spec["waitMs"].(float64); ok && v > 0 {
			waitMs = int(v)
			if waitMs > 15000 {
				waitMs = 15000
			}
		}
		prev := m.abLastSigOf(e)
		sigJS := abExtractSigJS(string(lit))
		deadline := time.Now().Add(time.Duration(waitMs) * time.Millisecond)
		for time.Now().Before(deadline) {
			var sig string
			err := runWithTimeout(ctx, func() error {
				v, err := chromedp.Run(e.ctx, chromedp.Evaluate[string](sigJS))
				if err == nil {
					sig = v
				}
				return err
			})
			// A page still loading reports no rows or a missing scope; taking
			// that as the new page would extract it half-built.
			pending := strings.HasPrefix(sig, "0:") || strings.HasPrefix(sig, "__")
			if err == nil && !pending && sig != prev {
				break
			}
			select {
			case <-ctx.Done():
				return "", ctx.Err()
			case <-time.After(300 * time.Millisecond):
			}
		}
	}
	val, err := m.abEval(ctx, e, script)
	if err != nil {
		return "", err
	}
	var payload map[string]any
	if json.Unmarshal([]byte(val), &payload) != nil {
		return capResult(val), nil
	}
	if msg, ok := payload["error"].(string); ok && msg != "" {
		return msg, nil
	}
	sig, _ := payload["sig"].(string)
	prev := m.abLastSigOf(e)
	m.setAbLastSig(e, sig)
	delete(payload, "sig")
	if spec["waitForNew"] == true && sig == prev {
		payload["unchanged"] = true
	}
	out, err := json.Marshal(payload)
	if err != nil {
		return capResult(val), nil
	}
	return string(out), nil
}

func (m *Manager) abLastSigOf(e *tabEntry) string {
	e.abMu.Lock()
	defer e.abMu.Unlock()
	return e.abLastSig
}

func (m *Manager) setAbLastSig(e *tabEntry, sig string) {
	e.abMu.Lock()
	defer e.abMu.Unlock()
	e.abLastSig = sig
}

func abExtractSigJS(specLit string) string {
	return fmt.Sprintf(`(() => {
		if (document.readyState === 'loading') return '__loading__';
		const spec = JSON.parse(%s);
		const norm = (v) => (v || '').replace(/\s+/g, ' ').trim();
		const vis = (el) => {
			if (!el.getClientRects || !el.getClientRects().length) return false;
			const cs = getComputedStyle(el);
			if (cs.display === 'none' || cs.visibility === 'hidden') return false;
			let n = el;
			while (n && n.nodeType === 1) {
				const s = getComputedStyle(n);
				if (s.display === 'none' || s.visibility === 'hidden') return false;
				if (n.getAttribute && n.getAttribute('aria-hidden') === 'true') return false;
				n = n.parentElement;
			}
			return true;
		};
		const scopeRoot = () => {
			if (!spec.scope || !String(spec.scope).trim()) return document.body;
			for (const part of String(spec.scope).split(',')) {
				const sel = part.trim();
				if (!sel) continue;
				let matches;
				try { matches = Array.from(document.querySelectorAll(sel)); }
				catch (err) { throw new Error('Invalid scope selector: ' + err.message); }
				for (const el of matches) if (vis(el)) return el;
			}
			return null;
		};
		let root;
		try { root = scopeRoot(); } catch (err) { return '__error__:' + err.message; }
		if (!root) return '__error__:No visible match for scope';
		let rows;
		try { rows = spec.items ? Array.from(root.querySelectorAll(spec.items)) : [root]; }
		catch (err) { return '__error__:' + err.message; }
		let count = 0;
		let first = '';
		let last = '';
		for (const el of rows) {
			if (!vis(el)) continue;
			const t = norm(el.innerText || el.textContent || '');
			if (!count) first = t;
			last = t;
			count++;
		}
		return count + ':' + first + '|' + last;
	})()`, specLit)
}

func (m *Manager) abScroll(ctx context.Context, e *tabEntry, specText string) (string, error) {
	lit, _ := json.Marshal(specText)
	script := fmt.Sprintf(`(() => {
		const spec = JSON.parse(%s);
		const scroller = document.scrollingElement || document.documentElement;
		const viewport = window.innerHeight || 800;
		const direction = spec.direction || 'down';
		const amount = Number(spec.amount) > 0 ? Number(spec.amount) : Math.round(viewport * 0.9);
		if (direction === 'top') window.scrollTo(0, 0);
		else if (direction === 'bottom') window.scrollTo(0, scroller.scrollHeight);
		else if (direction === 'up') window.scrollBy(0, -amount);
		else if (direction === 'down') window.scrollBy(0, amount);
		else return 'Invalid direction: ' + direction + ' (use up, down, top or bottom)';
		const y = window.scrollY || scroller.scrollTop || 0;
		return JSON.stringify({
			scrollY: Math.round(y),
			scrollHeight: scroller.scrollHeight,
			viewportHeight: viewport,
			atTop: y <= 0,
			atBottom: y + viewport >= scroller.scrollHeight - 2,
		});
	})()`, string(lit))
	val, err := m.abEval(ctx, e, script)
	if err != nil {
		return "", err
	}
	return capResult(val), nil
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
