package browser

import (
	"context"
	"fmt"
	"slices"
	"strings"
	"time"

	"github.com/MoeForge/moego/base64"
	"github.com/MoeForge/moego/json"
	"github.com/chromedp/chromedp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
)

const (
	defaultWaitTimeoutMs = 10000
	maxWaitTimeoutMs     = 60000
	waitPollInterval     = 150 * time.Millisecond
)

// handle runs one action under its own time budget, so a stuck page fails that
// action instead of holding the caller's whole script budget.
func (m *Manager) handle(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if err := m.waitForAgentControl(ctx, sessionID); err != nil {
		return tools.BrowserActionResult{}, err
	}
	budget := defaultActionTimeout
	if req.Action == "wait_for" {
		budget += maxWaitTimeoutMs * time.Millisecond
	}
	ctx, cancel := context.WithTimeout(ctx, budget)
	defer cancel()
	m.noticeLoss()
	m.markUsed(sessionID)
	before := m.TabsSnapshot(sessionID)
	defer func() {
		m.markUsed(sessionID)
		// Watchers show the page's address and follow the tab in use, which
		// change without the tab set changing.
		if !slices.Equal(before, m.TabsSnapshot(sessionID)) {
			m.notifyTabsChanged(sessionID)
		}
	}()
	acts := false
	switch req.Action {
	case "tabs", "tabs_json":
		m.syncTabs(ctx, sessionID)
	case "navigate", "close_tab":
	default:
		if err := m.readyTab(ctx, sessionID, req.TabID); err != nil {
			return tools.BrowserActionResult{Error: err.Error(), Notes: m.takeNotes(sessionID)}, nil
		}
		acts = req.Action == "click" || req.Action == "type" || req.Action == "run_js"
		m.focusTab(ctx, sessionID, req.TabID)
	}
	// Snapshot debug cursors so failures during this action can be noted
	// after it, without the agent having to poll network/console.
	var dbgEntry *tabEntry
	var dbgNetSince, dbgConsoleSince int64
	if entry, perr := m.pickTab(sessionID, req.TabID); perr == nil && entry.debug != nil {
		dbgEntry = entry
		dbgNetSince, dbgConsoleSince = entry.debug.seqs()
	}
	endAccept := func(context.Context) {}
	if req.AcceptDialog {
		if entry, err := m.pickTab(sessionID, req.TabID); err == nil {
			endAccept = entry.acceptNextDialog()
		}
	}
	res, err := m.dispatch(ctx, sessionID, req)
	if dbgEntry != nil && dbgEntry.debug != nil {
		failNotes := append(dbgEntry.debug.netFailuresSince(dbgNetSince), dbgEntry.debug.consoleErrorsSince(dbgConsoleSince)...)
		if len(failNotes) > 0 {
			res.Notes = append(res.Notes, failNotes...)
		}
	}
	if res.Error != "" || err != nil {
		done, stop := context.WithCancel(ctx)
		stop()
		endAccept(done)
	} else {
		endAccept(ctx)
	}
	if acts {
		m.syncTabs(ctx, sessionID)
		// The page's own answer also means its status events have arrived.
		if entry, err := m.pickTab(sessionID, req.TabID); err == nil && entry.away == "" {
			m.refreshTabMeta(entry)
		}
	}
	res.Notes = append(res.Notes, m.takeUserNote(sessionID)...)
	res.Notes = append(res.Notes, m.takeNotes(sessionID)...)
	return res, err
}

func (m *Manager) dispatch(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	switch req.Action {
	case "tabs_json":
		raw, err := json.Marshal(m.kernelTabs(sessionID))
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		return tools.BrowserActionResult{Result: string(raw)}, nil

	case "tabs":
		rows := m.tabRows(sessionID, true)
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
		return m.handleNavigate(ctx, sessionID, req)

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
		m.notifyTabsChanged(sessionID)
		return tools.BrowserActionResult{
			Result: formatTabHeader(entry.id, t, u) + "\nSwitched agent target to this tab.",
		}, nil

	case "snapshot", "click", "type":
		return m.handleInteraction(ctx, sessionID, req)

	case "locate":
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		out, err := m.callDriver(ctx, entry, map[string]any{
			"op":       "locate",
			"selector": strings.TrimSpace(req.Selector),
		})
		if err != nil {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v", entry.id, err)}, nil
		}
		if !out.OK {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %s", entry.id, out.Error)}, nil
		}
		return tools.BrowserActionResult{Result: out.Value}, nil

	case "get_content":
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		if m.abAvailable() {
			if val, err := m.abGetContent(ctx, entry, strings.TrimSpace(req.Selector)); err == nil {
				u, t := m.refreshTabMeta(entry)
				return tools.BrowserActionResult{Result: fmt.Sprintf("%s\n\n%s", formatTabHeader(entry.id, t, u), val)}, nil
			}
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
		if m.abAvailable() {
			if val, err := m.abQuery(ctx, entry, strings.TrimSpace(req.Selector)); err == nil {
				return tools.BrowserActionResult{Result: val}, nil
			}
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
		if m.abAvailable() {
			var val string
			var abErr error
			if req.Action == "extract" {
				val, abErr = m.abExtract(ctx, entry, req.Script)
			} else {
				val, abErr = m.abScroll(ctx, entry, req.Script)
			}
			if abErr == nil {
				return tools.BrowserActionResult{Result: val}, nil
			}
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
		if m.abAvailable() {
			if val, err := m.abEval(ctx, entry, req.Script); err == nil {
				return tools.BrowserActionResult{Result: capResult(val)}, nil
			}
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
		return m.handleWaitFor(ctx, sessionID, req)

	case "network":
		return m.handleNetwork(ctx, sessionID, req)

	case "console":
		return m.handleConsole(ctx, sessionID, req)

	case "screenshot":
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		if m.abAvailable() {
			if shot, err := m.abScreenshot(ctx, entry); err == nil && len(shot) > 0 {
				return m.screenshotResult(entry, shot), nil
			}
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
		return m.screenshotResult(entry, buf), nil

	default:
		return tools.BrowserActionResult{Error: fmt.Sprintf("Unknown browser action: %s", req.Action)}, nil
	}
}

func (m *Manager) screenshotResult(entry *tabEntry, png []byte) tools.BrowserActionResult {
	u, t := m.refreshTabMeta(entry)
	shot, mime := imageutil.Smaller(png, "image/png")
	return tools.BrowserActionResult{
		Result:      formatTabHeader(entry.id, t, u) + "\nScreenshot attached.",
		ImageBase64: base64.StdEncoding.EncodeToString(shot),
		ImageMime:   mime,
	}
}

func (m *Manager) handleNavigate(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if strings.TrimSpace(req.URL) == "" {
		return tools.BrowserActionResult{Error: "Missing URL for navigate action"}, nil
	}
	targetURL, err := navigableURL(req.URL)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	var entry *tabEntry
	if req.NewTab {
		entry, err = m.newTab(ctx, sessionID)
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
		entry, err = m.newTab(ctx, sessionID)
	}
	if err == nil && entry.away != "" {
		entry, _, err = m.reopenTab(ctx, sessionID, entry)
	}
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	m.focusTab(ctx, sessionID, entry.id)
	if m.abAvailable() {
		err := m.abNavigate(ctx, entry, targetURL)
		if emptyErrorPage(err) {
			return m.emptyErrorResult(entry, targetURL), nil
		}
		if err == nil {
			m.mu.Lock()
			entry.url, entry.title = targetURL, ""
			m.mu.Unlock()
			// A command on our own connection: the status events of this page
			// arrive before its reply.
			u, t := m.refreshTabMeta(entry)
			return tools.BrowserActionResult{Result: formatTabHeader(entry.id, t, u), Status: entry.httpStatus()}, nil
		}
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
	if emptyErrorPage(err) {
		return m.emptyErrorResult(entry, targetURL), nil
	}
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
		Status: entry.httpStatus(),
	}, nil
}

// emptyErrorPage reports Chromium's failure for an HTTP error with no body.
// The server did answer, so it is a page with a status, not a broken network.
func emptyErrorPage(err error) bool {
	return err != nil && strings.Contains(err.Error(), "ERR_HTTP_RESPONSE_CODE_FAILURE")
}

func (m *Manager) emptyErrorResult(entry *tabEntry, targetURL string) tools.BrowserActionResult {
	m.refreshTabMeta(entry)
	return tools.BrowserActionResult{
		Result: formatTabHeader(entry.id, "", targetURL),
		Status: entry.httpStatus(),
		Notes:  []string{"The server answered with an HTTP error and an empty page."},
	}
}

func (m *Manager) handleInteraction(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if req.Action != "snapshot" && strings.TrimSpace(req.Ref) == "" && strings.TrimSpace(req.Selector) == "" {
		return tools.BrowserActionResult{Error: fmt.Sprintf("'%s' needs a ref from a snapshot or a selector", req.Action)}, nil
	}
	entry, err := m.pickTab(sessionID, req.TabID)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	if m.abAvailable() && (req.Action == "snapshot" || req.Action == "click" || req.Action == "type") {
		if res, ok := m.abHandleInteraction(ctx, entry, req); ok {
			return res, nil
		}
	}
	out, err := m.callDriver(ctx, entry, map[string]any{
		"op":       req.Action,
		"ref":      strings.TrimSpace(req.Ref),
		"text":     req.Text,
		"submit":   req.Submit,
		"selector": strings.TrimSpace(req.Selector),
	})
	if err != nil {
		msg := fmt.Sprintf("[tab %s] %v", entry.id, err)
		if req.Action != "snapshot" {
			msg += mayHaveActed
		}
		return tools.BrowserActionResult{Error: msg}, nil
	}
	if !out.OK {
		return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %s", entry.id, out.Error)}, nil
	}
	if req.Action == "snapshot" {
		entry.setDriverRefs(true)
	}
	header := formatTabHeader(entry.id, out.Title, out.URL)
	hint := ""
	if req.Action != "snapshot" {
		hint = "\n(Take a new snapshot if the page changed.)"
	}
	return tools.BrowserActionResult{
		Result: fmt.Sprintf("%s\n\n%s%s", header, out.Value, hint),
	}, nil
}

func (m *Manager) handleWaitFor(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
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
		value := ""
		var title, url string
		if out, err := m.callDriver(ctx, entry, map[string]any{
			"op":          "wait",
			"selector":    strings.TrimSpace(req.Selector),
			"urlContains": req.URLContains,
			"text":        req.Text,
		}); err == nil && out.OK {
			value = out.Value
			title = out.Title
			url = out.URL
		}
		if value != "" {
			switch {
			case strings.Contains(value, "WF_OK"):
				return tools.BrowserActionResult{
					Result: fmt.Sprintf("Condition met after %dms\n%s", time.Since(started).Milliseconds(), formatTabHeader(entry.id, title, url)),
				}, nil
			case strings.Contains(value, "WF_ERR"):
				return tools.BrowserActionResult{
					Error: fmt.Sprintf("%s\n%s", value, formatTabHeader(entry.id, title, url)),
				}, nil
			case strings.Contains(value, "WF_HIDDEN"):
				hidden = true
			case strings.Contains(value, "WF_NO"):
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
}
// handleNetwork returns completed requests (finished/failed) after req.Since,
// optionally filtered. The result is JSON the kernel parses; next is the
// cursor to pass as since on the next read. Bodies are never included:
// the listener cannot fetch them, and they would leak page data.
func (m *Manager) handleNetwork(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	entry, err := m.pickTab(sessionID, req.TabID)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	if entry.debug == nil {
		entry.debug = newDebugLog()
	}
	limit := req.Limit
	if limit <= 0 {
		limit = 100
	}
	if limit > 500 {
		limit = 500
	}
	items, next, dropped, gap := entry.debug.netSince(req.Since, strings.TrimSpace(req.URLContains), req.Status, limit)
	if items == nil {
		items = []netEntry{}
	}
	payload := map[string]any{
		"tabId": entry.id, "items": items, "next": next, "dropped": dropped,
	}
	if gap {
		payload["gap"] = true
		payload["note"] = "earlier entries were dropped; since fell behind the retained window"
	}
	raw, err := json.Marshal(payload)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	return tools.BrowserActionResult{Result: string(raw)}, nil
}

func (m *Manager) handleConsole(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	entry, err := m.pickTab(sessionID, req.TabID)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	if entry.debug == nil {
		entry.debug = newDebugLog()
	}
	limit := req.Limit
	if limit <= 0 {
		limit = 100
	}
	if limit > 500 {
		limit = 500
	}
	items, next, dropped, gap := entry.debug.consoleSince(req.Since, strings.TrimSpace(req.Level), limit)
	if items == nil {
		items = []consoleEntry{}
	}
	payload := map[string]any{
		"tabId": entry.id, "items": items, "next": next, "dropped": dropped,
	}
	if gap {
		payload["gap"] = true
		payload["note"] = "earlier entries were dropped; since fell behind the retained window"
	}
	raw, err := json.Marshal(payload)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	return tools.BrowserActionResult{Result: string(raw)}, nil
}

