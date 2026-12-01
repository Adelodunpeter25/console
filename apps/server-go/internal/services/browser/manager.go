// Package browser provides a server-side headless Chromium backend for
// tools.BrowserHandler, removing the dependency on a connected desktop app.
package browser

import (
	"context"
	_ "embed"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"strings"
	"sync"
	"time"

	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/chromedp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

//go:embed driver.js
var driverJS string

const driverShimJS = `
(() => {
  if (window.__consoleDriverCall) return;
  const pending = new Map();
  const prevIpc = window.ipc;
  window.ipc = {
    postMessage: (raw) => {
      try {
        const msg = JSON.parse(raw);
        if (msg && msg.requestId && pending.has(msg.requestId)) {
          const resolve = pending.get(msg.requestId);
          pending.delete(msg.requestId);
          resolve(msg);
          return;
        }
      } catch (_) {}
      if (prevIpc && typeof prevIpc.postMessage === 'function') {
        prevIpc.postMessage(raw);
      }
    }
  };
  let seq = 0;
  window.__consoleDriverCall = (req) => new Promise((resolve) => {
    const id = 'srv-' + (++seq);
    pending.set(id, resolve);
    window.__consoleDriverApi.run(id, req);
  });
})();
`

var driverInitScript = driverJS + ";\n" + driverShimJS

const (
	defaultActionTimeout = 30 * time.Second
	defaultWaitTimeoutMs = 10000
	maxWaitTimeoutMs     = 60000
	waitPollInterval     = 150 * time.Millisecond
)

type tabEntry struct {
	id     string
	ctx    context.Context
	cancel context.CancelFunc
	url    string
	title  string
}

type sessionTabs struct {
	tabs     map[string]*tabEntry
	order    []string
	activeID string
}

type tabRow struct {
	ID     string `json:"id"`
	URL    string `json:"url"`
	Title  string `json:"title"`
	Active bool   `json:"active"`
}

type driverOutcome struct {
	Type      string `json:"type"`
	RequestID string `json:"requestId"`
	OK        bool   `json:"ok"`
	Value     string `json:"value"`
	Error     string `json:"error"`
	URL       string `json:"url"`
	Title     string `json:"title"`
}

// Manager owns a shared headless Chromium instance and per-session tab state.
type Manager struct {
	mu          sync.Mutex
	allocCtx    context.Context
	allocCancel context.CancelFunc
	browserCtx  context.Context
	browserStop context.CancelFunc
	sessions    map[string]*sessionTabs
	nextTabSeq  int
	closed      bool
}

// NewManager creates a browser manager. Chromium is started lazily on first use.
func NewManager() *Manager {
	return &Manager{
		sessions: map[string]*sessionTabs{},
	}
}

// HandlerFor returns a tools.BrowserHandler bound to sessionID.
func (m *Manager) HandlerFor(sessionID string) tools.BrowserHandler {
	return func(ctx context.Context, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
		return m.handle(ctx, sessionID, req)
	}
}

// DropSession closes all tabs owned by sessionID.
func (m *Manager) DropSession(sessionID string) {
	m.mu.Lock()
	st := m.sessions[sessionID]
	delete(m.sessions, sessionID)
	m.mu.Unlock()
	if st == nil {
		return
	}
	for _, tab := range st.tabs {
		tab.cancel()
	}
}

// Close shuts down all tabs and the headless Chromium process.
func (m *Manager) Close() {
	m.mu.Lock()
	if m.closed {
		m.mu.Unlock()
		return
	}
	m.closed = true
	sessions := m.sessions
	m.sessions = map[string]*sessionTabs{}
	browserStop := m.browserStop
	allocCancel := m.allocCancel
	m.browserStop = nil
	m.allocCancel = nil
	m.browserCtx = nil
	m.allocCtx = nil
	m.mu.Unlock()

	for _, st := range sessions {
		for _, tab := range st.tabs {
			tab.cancel()
		}
	}
	if browserStop != nil {
		browserStop()
	}
	if allocCancel != nil {
		allocCancel()
	}
}

func findBrowserBinary() (string, error) {
	for _, env := range []string{"CHROME_BIN", "CHROMIUM_BIN"} {
		if p := strings.TrimSpace(os.Getenv(env)); p != "" {
			if _, err := os.Stat(p); err == nil {
				return p, nil
			}
		}
	}
	candidates := []string{
		"chromium",
		"chromium-browser",
		"google-chrome",
		"google-chrome-stable",
		"microsoft-edge",
	}
	for _, name := range candidates {
		if p, err := exec.LookPath(name); err == nil {
			return p, nil
		}
	}
	return "", errors.New("no Chromium/Chrome binary found on server (install chromium or set CHROME_BIN)")
}

func (m *Manager) ensureBrowser() (context.Context, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.closed {
		return nil, errors.New("browser manager is closed")
	}
	if m.browserCtx != nil && m.browserCtx.Err() == nil {
		return m.browserCtx, nil
	}

	bin, err := findBrowserBinary()
	if err != nil {
		return nil, err
	}

	opts := append(chromedp.DefaultExecAllocatorOptions[:],
		chromedp.ExecPath(bin),
		chromedp.Flag("headless", "new"),
		chromedp.Flag("no-sandbox", true),
		chromedp.Flag("disable-dev-shm-usage", true),
		chromedp.Flag("disable-gpu", true),
		chromedp.WindowSize(1280, 800),
	)
	allocCtx, allocCancel := chromedp.NewExecAllocator(context.Background(), opts...)
	browserCtx, browserStop := chromedp.NewContext(allocCtx)
	if err := chromedp.Do(browserCtx); err != nil {
		browserStop()
		allocCancel()
		return nil, fmt.Errorf("failed to start headless browser (%s): %w", bin, err)
	}

	m.allocCtx = allocCtx
	m.allocCancel = allocCancel
	m.browserCtx = browserCtx
	m.browserStop = browserStop
	return m.browserCtx, nil
}

func (m *Manager) sessionLocked(sessionID string) *sessionTabs {
	st, ok := m.sessions[sessionID]
	if !ok {
		st = &sessionTabs{tabs: map[string]*tabEntry{}}
		m.sessions[sessionID] = st
	}
	return st
}

func (m *Manager) newTab(sessionID string) (*tabEntry, error) {
	browserCtx, err := m.ensureBrowser()
	if err != nil {
		return nil, err
	}
	tabCtx, tabCancel := chromedp.NewContext(browserCtx)
	if err := chromedp.Do(tabCtx, chromedp.Func(func(ctx context.Context, t *chromedp.Target) error {
		_, err := cdp.Call(ctx, t, page.AddScriptToEvaluateOnNewDocument, page.AddScriptToEvaluateOnNewDocumentParams{
			Source: driverInitScript,
		})
		return err
	})); err != nil {
		tabCancel()
		return nil, fmt.Errorf("failed to initialize browser tab: %w", err)
	}

	m.mu.Lock()
	defer m.mu.Unlock()
	if m.closed {
		tabCancel()
		return nil, errors.New("browser manager is closed")
	}
	m.nextTabSeq++
	id := fmt.Sprintf("tab-%d", m.nextTabSeq)
	entry := &tabEntry{
		id:     id,
		ctx:    tabCtx,
		cancel: tabCancel,
		url:    "about:blank",
		title:  "New Tab",
	}
	st := m.sessionLocked(sessionID)
	st.tabs[id] = entry
	st.order = append(st.order, id)
	st.activeID = id
	return entry, nil
}

func (m *Manager) pickTab(sessionID, tabID string) (*tabEntry, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	st := m.sessions[sessionID]
	if st == nil || len(st.tabs) == 0 {
		return nil, errors.New("no browser tabs are open in this session; use navigate to open one")
	}
	if id := strings.TrimSpace(tabID); id != "" {
		entry, ok := st.tabs[id]
		if !ok {
			return nil, fmt.Errorf("no browser tab with id %q in this session", id)
		}
		st.activeID = id
		return entry, nil
	}
	if st.activeID != "" {
		if entry, ok := st.tabs[st.activeID]; ok {
			return entry, nil
		}
	}
	for i := len(st.order) - 1; i >= 0; i-- {
		if entry, ok := st.tabs[st.order[i]]; ok {
			st.activeID = entry.id
			return entry, nil
		}
	}
	return nil, errors.New("no active browser tab in this session")
}

func (m *Manager) findMatchingTab(sessionID, targetURL string) *tabEntry {
	cleanTarget := strings.TrimRight(strings.TrimSpace(targetURL), "/")
	if cleanTarget == "" {
		return nil
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	st := m.sessions[sessionID]
	if st == nil {
		return nil
	}
	for _, id := range st.order {
		entry, ok := st.tabs[id]
		if !ok {
			continue
		}
		cleanURL := strings.TrimRight(strings.TrimSpace(entry.url), "/")
		if cleanURL != "" && (cleanURL == cleanTarget || strings.HasPrefix(cleanURL, cleanTarget) || strings.HasPrefix(cleanTarget, cleanURL)) {
			return entry
		}
	}
	return nil
}

func (m *Manager) closeTab(sessionID, tabID string) (*tabEntry, string, error) {
	m.mu.Lock()
	st := m.sessions[sessionID]
	if st == nil || len(st.tabs) == 0 {
		m.mu.Unlock()
		return nil, "", errors.New("no browser tabs are open in this session")
	}
	id := strings.TrimSpace(tabID)
	if id == "" {
		id = st.activeID
	}
	entry, ok := st.tabs[id]
	if !ok {
		m.mu.Unlock()
		return nil, "", fmt.Errorf("no browser tab with id %q in this session", id)
	}
	delete(st.tabs, id)
	filtered := st.order[:0]
	for _, oid := range st.order {
		if oid != id {
			filtered = append(filtered, oid)
		}
	}
	st.order = filtered
	if st.activeID == id {
		st.activeID = ""
		if len(st.order) > 0 {
			st.activeID = st.order[len(st.order)-1]
		}
	}
	nextID := st.activeID
	m.mu.Unlock()

	entry.cancel()
	return entry, nextID, nil
}

func (m *Manager) listTabs(sessionID string) []tabRow {
	m.mu.Lock()
	st := m.sessions[sessionID]
	if st == nil {
		m.mu.Unlock()
		return nil
	}
	entries := make([]*tabEntry, 0, len(st.order))
	activeID := st.activeID
	for _, id := range st.order {
		if e, ok := st.tabs[id]; ok {
			entries = append(entries, e)
		}
	}
	m.mu.Unlock()

	rows := make([]tabRow, 0, len(entries))
	for _, e := range entries {
		u, t := m.refreshTabMeta(e)
		rows = append(rows, tabRow{
			ID:     e.id,
			URL:    u,
			Title:  t,
			Active: e.id == activeID,
		})
	}
	return rows
}

func (m *Manager) refreshTabMeta(e *tabEntry) (string, string) {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	var u, t string
	err := runWithTimeout(ctx, func() error {
		var err error
		u, err = chromedp.Run(e.ctx, chromedp.Location())
		if err != nil {
			return err
		}
		t, err = chromedp.Run(e.ctx, chromedp.Title())
		return err
	})
	m.mu.Lock()
	defer m.mu.Unlock()
	if err == nil {
		if u != "" {
			e.url = u
		}
		e.title = t
	}
	return e.url, e.title
}

func runWithTimeout(ctx context.Context, fn func() error) error {
	if ctx == nil {
		ctx = context.Background()
	}
	if _, hasDeadline := ctx.Deadline(); !hasDeadline {
		var cancel context.CancelFunc
		ctx, cancel = context.WithTimeout(ctx, defaultActionTimeout)
		defer cancel()
	}
	done := make(chan error, 1)
	go func() {
		done <- fn()
	}()
	select {
	case err := <-done:
		return err
	case <-ctx.Done():
		return ctx.Err()
	}
}

func (m *Manager) ensureDriver(ctx context.Context, e *tabEntry) error {
	return runWithTimeout(ctx, func() error {
		installed, err := chromedp.Run(e.ctx, chromedp.Evaluate[bool]("Boolean(window.__consoleDriverCall)"))
		if err != nil {
			return err
		}
		if installed {
			return nil
		}
		_, err = chromedp.Run(e.ctx, chromedp.Evaluate[chromedp.Void](driverInitScript))
		return err
	})
}

func (m *Manager) callDriver(ctx context.Context, e *tabEntry, req map[string]any) (driverOutcome, error) {
	if err := m.ensureDriver(ctx, e); err != nil {
		return driverOutcome{}, err
	}
	payload, err := json.Marshal(req)
	if err != nil {
		return driverOutcome{}, err
	}
	expr := fmt.Sprintf("window.__consoleDriverCall(%s)", string(payload))
	var out driverOutcome
	err = runWithTimeout(ctx, func() error {
		var err error
		out, err = chromedp.Run(e.ctx, chromedp.Evaluate[driverOutcome](expr, chromedp.EvalAwaitPromise))
		return err
	})
	if err != nil {
		return driverOutcome{}, err
	}
	m.mu.Lock()
	if out.URL != "" {
		e.url = out.URL
	}
	if out.Title != "" {
		e.title = out.Title
	}
	m.mu.Unlock()
	return out, nil
}

func formatTabHeader(id, title, url string) string {
	return fmt.Sprintf("Tab: %s\nTitle: %s\nURL: %s", id, title, url)
}

func (m *Manager) handle(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	switch req.Action {
	case "tabs_json":
		rows := m.listTabs(sessionID)
		if rows == nil {
			rows = []tabRow{}
		}
		raw, err := json.Marshal(rows)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		return tools.BrowserActionResult{Result: string(raw)}, nil

	case "tabs":
		rows := m.listTabs(sessionID)
		if len(rows) == 0 {
			return tools.BrowserActionResult{Result: "No browser tabs are open in this session. Use navigate to open one."}, nil
		}
		var lines []string
		for _, r := range rows {
			mark := ""
			if r.Active {
				mark = " (agent target)"
			}
			lines = append(lines, fmt.Sprintf("- %s%s: %q %s", r.ID, mark, r.Title, r.URL))
		}
		return tools.BrowserActionResult{Result: strings.Join(lines, "\n")}, nil

	case "navigate":
		targetURL := strings.TrimSpace(req.URL)
		if targetURL == "" {
			return tools.BrowserActionResult{Error: "Missing URL for navigate action"}, nil
		}
		var entry *tabEntry
		var err error
		if req.NewTab {
			entry, err = m.newTab(sessionID)
		} else if strings.TrimSpace(req.TabID) != "" {
			entry, err = m.pickTab(sessionID, req.TabID)
		} else if matched := m.findMatchingTab(sessionID, targetURL); matched != nil {
			entry = matched
			m.mu.Lock()
			if st := m.sessions[sessionID]; st != nil {
				st.activeID = entry.id
			}
			m.mu.Unlock()
		} else {
			entry, err = m.newTab(sessionID)
		}
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}

		var liveURL, title string
		err = runWithTimeout(ctx, func() error {
			if err := chromedp.Do(entry.ctx,
				chromedp.Navigate(targetURL),
				chromedp.WaitReady(chromedp.CSS("body")),
			); err != nil {
				return err
			}
			var err error
			liveURL, err = chromedp.Run(entry.ctx, chromedp.Location())
			if err != nil {
				return err
			}
			title, err = chromedp.Run(entry.ctx, chromedp.Title())
			return err
		})
		if err != nil {
			return tools.BrowserActionResult{Error: fmt.Sprintf("Failed to load %s: %v", targetURL, err)}, nil
		}
		if liveURL == "" {
			liveURL = targetURL
		}
		m.mu.Lock()
		entry.url = liveURL
		entry.title = title
		m.mu.Unlock()
		return tools.BrowserActionResult{
			Result: formatTabHeader(entry.id, title, liveURL),
		}, nil

	case "close_tab":
		entry, nextID, err := m.closeTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		nextMsg := "No browser tabs are open in this session."
		if nextID != "" {
			nextMsg = fmt.Sprintf("Agent target is now tab '%s'.", nextID)
		}
		return tools.BrowserActionResult{
			Result: fmt.Sprintf("Tab: %s\nClosed: %s\n%s", entry.id, entry.url, nextMsg),
		}, nil

	case "switch_tab":
		if strings.TrimSpace(req.TabID) == "" {
			return tools.BrowserActionResult{Error: "'switch_tab' needs a tabId"}, nil
		}
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		u, t := m.refreshTabMeta(entry)
		return tools.BrowserActionResult{
			Result: formatTabHeader(entry.id, t, u) + "\nSwitched agent target to this tab.",
		}, nil

	case "snapshot", "click", "type":
		if req.Action != "snapshot" && strings.TrimSpace(req.Ref) == "" && strings.TrimSpace(req.Selector) == "" {
			return tools.BrowserActionResult{Error: fmt.Sprintf("'%s' needs a ref from a snapshot or a selector", req.Action)}, nil
		}
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		out, err := m.callDriver(ctx, entry, map[string]any{
			"op":       req.Action,
			"ref":      strings.TrimSpace(req.Ref),
			"text":     req.Text,
			"submit":   req.Submit,
			"selector": strings.TrimSpace(req.Selector),
		})
		if err != nil {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v", entry.id, err)}, nil
		}
		if !out.OK {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %s", entry.id, out.Error)}, nil
		}
		header := formatTabHeader(entry.id, out.Title, out.URL)
		hint := ""
		if req.Action != "snapshot" {
			hint = "\n(Take a new snapshot if the page changed.)"
		}
		return tools.BrowserActionResult{
			Result: fmt.Sprintf("%s\n\n%s%s", header, out.Value, hint),
		}, nil

	case "get_content":
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		out, err := m.callDriver(ctx, entry, map[string]any{
			"op":       "content",
			"selector": strings.TrimSpace(req.Selector),
		})
		if err != nil {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v", entry.id, err)}, nil
		}
		if !out.OK {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %s", entry.id, out.Error)}, nil
		}
		return tools.BrowserActionResult{
			Result: fmt.Sprintf("%s\n\n%s", formatTabHeader(entry.id, out.Title, out.URL), out.Value),
		}, nil

	case "query":
		if strings.TrimSpace(req.Selector) == "" {
			return tools.BrowserActionResult{Error: "Missing selector for query action"}, nil
		}
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		out, err := m.callDriver(ctx, entry, map[string]any{
			"op":       "query",
			"selector": strings.TrimSpace(req.Selector),
		})
		if err != nil {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v", entry.id, err)}, nil
		}
		if !out.OK {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %s", entry.id, out.Error)}, nil
		}
		return tools.BrowserActionResult{Result: out.Value}, nil

	case "extract", "scroll":
		if strings.TrimSpace(req.Script) == "" {
			return tools.BrowserActionResult{Error: fmt.Sprintf("Missing spec for %s action", req.Action)}, nil
		}
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		out, err := m.callDriver(ctx, entry, map[string]any{
			"op":   req.Action,
			"spec": req.Script,
		})
		if err != nil {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v", entry.id, err)}, nil
		}
		if !out.OK {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %s", entry.id, out.Error)}, nil
		}
		return tools.BrowserActionResult{Result: out.Value}, nil

	case "run_js":
		if strings.TrimSpace(req.Script) == "" {
			return tools.BrowserActionResult{Error: "Missing script for run_js action"}, nil
		}
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		out, err := m.callDriver(ctx, entry, map[string]any{
			"op":     "eval",
			"script": req.Script,
		})
		if err != nil {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v", entry.id, err)}, nil
		}
		if !out.OK {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %s", entry.id, out.Error)}, nil
		}
		return tools.BrowserActionResult{Result: out.Value}, nil

	case "wait_for":
		if strings.TrimSpace(req.Selector) == "" && req.URLContains == "" && req.Text == "" {
			return tools.BrowserActionResult{Error: "wait_for needs at least one of selector, urlContains, or text"}, nil
		}
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		timeoutMs := req.TimeoutMs
		if timeoutMs <= 0 {
			timeoutMs = defaultWaitTimeoutMs
		}
		if timeoutMs > maxWaitTimeoutMs {
			timeoutMs = maxWaitTimeoutMs
		}
		deadline := time.Now().Add(time.Duration(timeoutMs) * time.Millisecond)
		started := time.Now()
		hidden := false
		for {
			out, err := m.callDriver(ctx, entry, map[string]any{
				"op":          "wait",
				"selector":    strings.TrimSpace(req.Selector),
				"urlContains": req.URLContains,
				"text":        req.Text,
			})
			if err == nil && out.OK {
				switch {
				case strings.Contains(out.Value, "WF_OK"):
					return tools.BrowserActionResult{
						Result: fmt.Sprintf("Condition met after %dms\n%s", time.Since(started).Milliseconds(), formatTabHeader(entry.id, out.Title, out.URL)),
					}, nil
				case strings.Contains(out.Value, "WF_ERR"):
					return tools.BrowserActionResult{
						Error: fmt.Sprintf("%s\n%s", out.Value, formatTabHeader(entry.id, out.Title, out.URL)),
					}, nil
				case strings.Contains(out.Value, "WF_HIDDEN"):
					hidden = true
				case strings.Contains(out.Value, "WF_NO"):
					hidden = false
				}
			}
			if time.Now().After(deadline) {
				u, t := m.refreshTabMeta(entry)
				if hidden {
					return tools.BrowserActionResult{
						Error: fmt.Sprintf("Timed out after %dms: the selector matched an element that is not visible\n%s", timeoutMs, formatTabHeader(entry.id, t, u)),
					}, nil
				}
				return tools.BrowserActionResult{
					Error: fmt.Sprintf("Timed out after %dms waiting for the condition\n%s", timeoutMs, formatTabHeader(entry.id, t, u)),
				}, nil
			}
			select {
			case <-ctx.Done():
				return tools.BrowserActionResult{}, ctx.Err()
			case <-time.After(waitPollInterval):
			}
		}

	case "screenshot":
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		var buf []byte
		err = runWithTimeout(ctx, func() error {
			var err error
			buf, err = chromedp.Run(entry.ctx, chromedp.CaptureScreenshot())
			return err
		})
		if err != nil {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] screenshot failed: %v", entry.id, err)}, nil
		}
		u, t := m.refreshTabMeta(entry)
		return tools.BrowserActionResult{
			Result:      formatTabHeader(entry.id, t, u) + "\nScreenshot attached.",
			ImageBase64: base64.StdEncoding.EncodeToString(buf),
		}, nil

	default:
		return tools.BrowserActionResult{Error: fmt.Sprintf("Unknown browser action: %s", req.Action)}, nil
	}
}
