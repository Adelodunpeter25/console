package browser

import (
	"context"
	"fmt"
	"os"
	"strings"
	"time"

	"github.com/MoeForge/moego/json"
)

// The remaining page actions over agent-browser. Each mirrors the built-in
// driver's op semantics (same result text/shape) so handle() can fall back
// to driver.js only when agent-browser is absent or errors. All run through
// abEval, which binds the session to this tab's target first.

func capResult(s string) string {
	if len(s) > 30000 {
		return s[:30000] + "\n...[truncated: " + fmt.Sprint(len(s)) + " chars total]"
	}
	return s
}

// abGetContent mirrors the driver's content op: whole-page innerText, or the
// first 20 matches' text for a selector.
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
		deadline := time.Now().Add(time.Duration(waitMs) * time.Millisecond)
		for time.Now().Before(deadline) {
			sig, err := m.abEval(ctx, e, abExtractSigJS(string(lit)))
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

func (m *Manager) abWaitCheck(ctx context.Context, e *tabEntry, selector, urlContains, text string) (string, error) {
	selLit, _ := json.Marshal(selector)
	urlLit, _ := json.Marshal(urlContains)
	textLit, _ := json.Marshal(text)
	script := fmt.Sprintf(`(() => {
		const sel = %s;
		const urlPart = %s;
		const waitText = %s;
		let matches = null;
		if (sel) {
			try { matches = Array.from(document.querySelectorAll(sel)); }
			catch (err) { return 'WF_ERR: Invalid selector: ' + err.message; }
		}
		if (urlPart && !location.href.includes(urlPart)) return 'WF_NO';
		if (waitText && !(document.body && document.body.innerText.includes(waitText))) return 'WF_NO';
		if (matches) {
			if (!matches.length) return 'WF_NO';
			const hiddenDeep = (el) => {
				for (let n = el; n && n.nodeType === 1; n = n.parentElement) {
					if (n.getAttribute && n.getAttribute('aria-hidden') === 'true') return true;
					if (n.hasAttribute && (n.hasAttribute('inert') || n.inert)) return true;
				}
				return false;
			};
			const visible = matches.some((el) => {
				if (!el.isConnected || el.hidden) return false;
				let cs;
				try { cs = getComputedStyle(el); } catch (_) { return false; }
				if (cs.display === 'none' || cs.visibility === 'hidden' || cs.visibility === 'collapse' || cs.opacity === '0') return false;
				const tag = el.tagName || '';
				if (tag !== 'BODY' && tag !== 'HTML' && tag !== 'OPTION' && tag !== 'OPTGROUP') {
					const r = el.getBoundingClientRect();
					if (!r.width && !r.height) return false;
				}
				return !hiddenDeep(el);
			});
			if (!visible) return 'WF_HIDDEN';
		}
		return 'WF_OK';
	})()`, string(selLit), string(urlLit), string(textLit))
	return m.abEval(ctx, e, script)
}

func (m *Manager) abScreenshot(ctx context.Context, e *tabEntry) ([]byte, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return nil, err
	}
	f, err := os.CreateTemp("", "console-ab-shot-*.png")
	if err != nil {
		return nil, err
	}
	path := f.Name()
	_ = f.Close()
	defer os.Remove(path)
	if _, err := m.abRun(ctx, e, "screenshot", path); err != nil {
		return nil, err
	}
	return os.ReadFile(path)
}
