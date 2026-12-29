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
	// networkIdleQuiet is how long no request may be in flight before
	// networkIdle counts as settled. Two poll intervals absorbs event lag.
	networkIdleQuiet = 300 * time.Millisecond
	// domStableQuiet is how long the page markup must stay unchanged for a
	// stable wait to be satisfied.
	domStableQuiet = 500 * time.Millisecond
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
		acts = req.Action == "click" || req.Action == "type" || req.Action == "run_js" || req.Action == "right_click" || req.Action == "drag" || req.Action == "press" || req.Action == "paste"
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

	case "hover":
		return m.handleHover(ctx, sessionID, req)

	case "right_click":
		return m.handleRightClick(ctx, sessionID, req)

	case "drag":
		return m.handleDrag(ctx, sessionID, req)

	case "press":
		return m.handlePress(ctx, sessionID, req)

	case "paste":
		return m.handlePaste(ctx, sessionID, req)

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
			"ref":      strings.TrimSpace(req.Ref),
		})
		if err != nil {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v", entry.id, err)}, nil
		}
		if !out.OK {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %s", entry.id, out.Error)}, nil
		}
		return tools.BrowserActionResult{Result: out.Value}, nil

	case "domsig":
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		out, err := m.callDriver(ctx, entry, map[string]any{"op": "domsig"})
		if err != nil || !out.OK {
			return tools.BrowserActionResult{}, nil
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
		val, form, evalErr := m.runEval(ctx, entry, req.Script)
		if evalErr != nil {
			return tools.BrowserActionResult{Error: cleanPageError(evalErr.Error())}, nil
		}
		if form == "stmts" && val == "__console_eval_marker__" {
			val = ""
		}
		return tools.BrowserActionResult{Result: val}, nil

	case "wait_for":
		return m.handleWaitFor(ctx, sessionID, req)

	case "network":
		return m.handleNetwork(ctx, sessionID, req)

	case "console":
		return m.handleConsole(ctx, sessionID, req)

	case "performance":
		return m.handlePerformance(ctx, sessionID, req)

	case "screenshot":
		entry, err := m.pickTab(sessionID, req.TabID)
		if err != nil {
			return tools.BrowserActionResult{Error: err.Error()}, nil
		}
		if m.abAvailable() && req.Clip == nil {
			if shot, err := m.abScreenshot(ctx, entry, req.FullPage); err == nil && len(shot) > 0 {
				return m.screenshotResult(entry, shot), nil
			}
		}
		var buf []byte
		err = runWithTimeout(ctx, func() error {
			var err error
			if req.Clip != nil {
				err = chromedp.Do(entry.ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
					var cerr error
					buf, cerr = clipScreenshot(c, t, req.Clip)
					return cerr
				}))
			} else if req.FullPage {
				buf, err = chromedp.Run(entry.ctx, chromedp.FullScreenshot(100))
			} else {
				buf, err = chromedp.Run(entry.ctx, chromedp.CaptureScreenshot())
			}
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

// handleHover moves the real pointer so CSS :hover applies; synthetic DOM
// events do not trigger it. The driver's JS events are the fallback.
func (m *Manager) handleHover(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if strings.TrimSpace(req.Ref) == "" && strings.TrimSpace(req.Selector) == "" {
		return tools.BrowserActionResult{Error: "'hover' needs a ref from a snapshot or a selector"}, nil
	}
	entry, err := m.pickTab(sessionID, req.TabID)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	call := func(point bool) (driverOutcome, tools.BrowserActionResult, bool) {
		out, err := m.callDriver(ctx, entry, map[string]any{
			"op":       "hover",
			"ref":      strings.TrimSpace(req.Ref),
			"selector": strings.TrimSpace(req.Selector),
			"point":    point,
		})
		if err != nil {
			return out, tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %v%s", entry.id, err, mayHaveActed)}, false
		}
		if !out.OK {
			return out, tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] %s", entry.id, out.Error)}, false
		}
		return out, tools.BrowserActionResult{}, true
	}
	out, failed, ok := call(true)
	if !ok {
		return failed, nil
	}
	var pt struct {
		Label string  `json:"label"`
		X     float64 `json:"x"`
		Y     float64 `json:"y"`
	}
	if json.Unmarshal([]byte(out.Value), &pt) == nil {
		moveErr := chromedp.Do(entry.ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
			return mouseInput(c, t, Input{Kind: "move"}, pt.X, pt.Y)
		}))
		if moveErr == nil {
			return tools.BrowserActionResult{Result: fmt.Sprintf("%s\n\nHovered %s.\n(Take a new snapshot if the page changed.)", formatTabHeader(entry.id, out.Title, out.URL), pt.Label)}, nil
		}
	}
	out, failed, ok = call(false)
	if !ok {
		return failed, nil
	}
	return tools.BrowserActionResult{Result: fmt.Sprintf("%s\n\n%s\n(Take a new snapshot if the page changed.)", formatTabHeader(entry.id, out.Title, out.URL), out.Value)}, nil
}

func (m *Manager) handleWaitFor(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	hasDOM := strings.TrimSpace(req.Selector) != "" || req.URLContains != "" || req.Text != ""
	if !hasDOM && !req.WaitNetworkIdle && !req.WaitStable && strings.TrimSpace(req.WaitResponse) == "" {
		return tools.BrowserActionResult{Error: "wait_for needs at least one of selector, urlContains, text, networkIdle, stable, or response"}, nil
	}
	entry, err := m.pickTab(sessionID, req.TabID)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	if entry.debug == nil {
		entry.debug = newDebugLog()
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
	// Response matching starts from the cursor at wait entry, so a
	// request that completed before this wait began does not satisfy it.
	netSince, _ := entry.debug.seqs()
	var matched netEntry
	matchedFound := false
	quietSince := started
	lastSig, sigSince := "", time.Now()
	for {
		value := ""
		var title, url string
		if hasDOM {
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
		}
		domOK := !hasDOM
		if value != "" {
			switch {
			case strings.Contains(value, "WF_OK"):
				domOK = true
			case strings.Contains(value, "WF_ERR"):
				return tools.BrowserActionResult{Error: fmt.Sprintf("%s\n%s", value, formatTabHeader(entry.id, title, url))}, nil
			case strings.Contains(value, "WF_HIDDEN"):
				hidden = true
			case strings.Contains(value, "WF_NO"):
				hidden = false
			}
		}
		// Network conditions (all must hold alongside any DOM one).
		pending := entry.debug.inflightSnapshot("")
		if req.WaitNetworkIdle {
			if len(pending) > 0 {
				quietSince = time.Now()
			}
		}
		idleOK := !req.WaitNetworkIdle || (len(pending) == 0 && time.Since(quietSince) >= networkIdleQuiet)
		if strings.TrimSpace(req.WaitResponse) != "" && !matchedFound {
			if e, ok := entry.debug.responseSince(netSince, strings.TrimSpace(req.WaitResponse)); ok {
				matched = e
				matchedFound = true
			}
		}
		respOK := strings.TrimSpace(req.WaitResponse) == "" || matchedFound
		stableOK := !req.WaitStable
		if req.WaitStable {
			if out, err := m.callDriver(ctx, entry, map[string]any{"op": "domsig"}); err == nil && out.OK {
				if out.Value != lastSig {
					lastSig, sigSince = out.Value, time.Now()
				}
				stableOK = time.Since(sigSince) >= domStableQuiet
				if title == "" {
					title, url = out.Title, out.URL
				}
			}
		}
		if domOK && idleOK && respOK && stableOK {
			result := fmt.Sprintf("Condition met after %dms\n%s", time.Since(started).Milliseconds(), formatTabHeader(entry.id, title, url))
			if strings.TrimSpace(req.WaitResponse) != "" {
				result += fmt.Sprintf("\nResponse: %s %s -> %d %s", matched.Method, matched.URL, matched.Status, matched.StatusText)
			}
			return tools.BrowserActionResult{Result: result}, nil
		}
		if time.Now().After(deadline) {
			u, t := m.refreshTabMeta(entry)
			if hidden && hasDOM {
				return tools.BrowserActionResult{Error: fmt.Sprintf("Timed out after %dms: the selector matched an element that is not visible\n%s", timeoutMs, formatTabHeader(entry.id, t, u))}, nil
			}
			msg := fmt.Sprintf("Timed out after %dms waiting for the condition\n%s", timeoutMs, formatTabHeader(entry.id, t, u))
			if req.WaitNetworkIdle && len(pending) > 0 {
				msg += "\nStill loading: " + pendingSummary(pending)
			}
			if strings.TrimSpace(req.WaitResponse) != "" && !matchedFound {
				msg += fmt.Sprintf("\nNo response matching %q arrived", strings.TrimSpace(req.WaitResponse))
			}
			return tools.BrowserActionResult{Error: msg}, nil
		}
		select {
		case <-ctx.Done():
			return tools.BrowserActionResult{}, ctx.Err()
		case <-time.After(waitPollInterval):
		}
	}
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

// evalWrap forms for statements using top-level return/await, which bare
// eval rejects on both backends. Form 1 (expression) keeps a trailing
// expression as the result; form 2 runs the script as a function body so
// its own return statements produce the value.
func evalWrapExpr(script string) string {
	return "(async () => (" + script + "))()"
}

func evalWrapStmts(script string) string {
	return "(async () => {\n" + script + "\n})()"
}

// isEvalSyntaxReject reports the page syntax errors that mean "wrap me":
// illegal return, or await outside an async function.
func isEvalSyntaxReject(msg string) bool {
	lower := strings.ToLower(msg)
	return strings.Contains(lower, "illegal return") || strings.Contains(lower, "await is only valid")
}

// isEvalParseFailure reports any page SyntaxError. A parse failure means
// nothing executed, so retrying in another wrap form cannot re-run effects.
func isEvalParseFailure(msg string) bool {
	return strings.Contains(msg, "SyntaxError")
}

// cleanPageError reduces a page/driver error to the page message alone:
// first meaningful line, host frames and wrapper prefixes stripped.
func cleanPageError(msg string) string {
	for _, line := range strings.Split(msg, "\n") {
		line = strings.TrimSpace(line)
		if line == "" {
			continue
		}
		if strings.HasPrefix(line, "at ") && (strings.Contains(line, "eval") || strings.Contains(line, "init") || strings.Contains(line, ".js") || strings.Contains(line, "<anonymous>")) {
			continue
		}
		for {
			stripped := false
			for _, p := range []string{"Evaluation error: ", "✗ Evaluation error: ", "✗ ", "[tab ", "JavaScript error: "} {
				if strings.HasPrefix(line, p) {
					if p == "[tab " {
						if idx := strings.Index(line, "] "); idx >= 0 {
							line = strings.TrimSpace(line[idx+2:])
							stripped = true
						}
					} else {
						line = strings.TrimSpace(strings.TrimPrefix(line, p))
						stripped = true
					}
				}
			}
			if !stripped {
				break
			}
		}
		if line != "" {
			return clip(line, 500)
		}
	}
	return clip(strings.TrimSpace(msg), 500)
}

// runEval executes a script with driver-identical semantics on whichever
// backend serves it, retrying once wrapped if bare eval rejects top-level
// return/await syntax. The second result reports whether a wrap was used
// and what it meant: "expr" (value returned), "stmts" (marker, no value),
// or "" (ran as written). Errors come back cleaned to the page message.
func (m *Manager) runEval(ctx context.Context, entry *tabEntry, script string) (string, string, error) {
	val, err := m.evalOnce(ctx, entry, script)
	if err == nil {
		return val, "", nil
	}
	if !isEvalSyntaxReject(err.Error()) {
		return "", "", fmt.Errorf("%s", cleanPageError(err.Error()))
	}
	// Scripts with their own top-level return can never parse as an
	// expression, so go straight to the statement form for them. A
	// genuine syntax error in the original surfaces unchanged there too.
	if !strings.HasPrefix(strings.TrimSpace(script), "return ") && !strings.Contains(script, "\nreturn ") && !strings.HasPrefix(strings.TrimSpace(script), "return\t") && !strings.Contains(script, "; return ") && !strings.Contains(script, ";return ") {

		val, err = m.evalOnce(ctx, entry, evalWrapExpr(script))
		if err == nil {
			return val, "expr", nil
		}
		if !isEvalParseFailure(err.Error()) {
			// Expression form failed at runtime: do not retry as statements,
			// which would re-run effects and mask the real page error. A parse
			// failure (e.g. const in expression position) ran nothing, so it
			// falls through to the statement form below.
			return "", "", fmt.Errorf("%s", cleanPageError(err.Error()))
		}
	}
	val, err = m.evalOnce(ctx, entry, evalWrapStmts(script))
	if err != nil {
		return "", "", fmt.Errorf("%s", cleanPageError(err.Error()))
	}
	if val == "__console_eval_marker__" {
		val = ""
	}
	return val, "stmts", nil
}

// evalOnce runs one script text on the available backend. Unlike the old
// run_js case it does not silently fall back from agent-browser to the
// driver on error: a page error must surface once, not run twice.
func (m *Manager) evalOnce(ctx context.Context, entry *tabEntry, script string) (string, error) {
	if m.abAvailable() {
		val, err := m.abEval(ctx, entry, script)
		if err == nil {
			return capResult(val), nil
		}
		return "", err
	}
	out, err := m.callDriver(ctx, entry, map[string]any{"op": "eval", "script": script})
	if err != nil {
		return "", err
	}
	if !out.OK {
		return "", fmt.Errorf("%s", out.Error)
	}
	return out.Value, nil
}

// handlePerformance reads navigation timing plus buffered vitals from
// the page in one evaluate, filtering resources server-side so the
// agent never hauls raw entries through evaluate. Resources come from
// the performance timeline (available after load); vitals come from
// the pre-load observer buffer in perfInitJS.
func (m *Manager) handlePerformance(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	entry, err := m.pickTab(sessionID, req.TabID)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	if entry.away != "" {
		return tools.BrowserActionResult{Error: "tab has no live page to measure"}, nil
	}
	limit := req.Limit
	if limit <= 0 {
		limit = 100
	}
	if limit > 500 {
		limit = 500
	}
	script := fmt.Sprintf(perfReadJS, strings.TrimSpace(req.URLContains), req.Status, limit)
	val, _, evalErr := m.runEval(ctx, entry, script)
	if evalErr != nil {
		return tools.BrowserActionResult{Error: cleanPageError(evalErr.Error())}, nil
	}
	return tools.BrowserActionResult{Result: val}, nil
}

// perfReadJS is an expression (no return needed) so both backends run it
// as written. %q = urlContains, %d = min status (0 = any), %d = resource limit.
const perfReadJS = `(() => {
  const nav = (performance.getEntriesByType("navigation") || [])[0] || {};
  const timing = {
    domContentLoadedMs: Math.round(nav.domContentLoadedEventEnd || 0),
    loadMs: Math.round(nav.loadEventEnd || 0),
    responseStartMs: Math.round(nav.responseStart || 0),
    transferSize: nav.transferSize || 0,
    decodedBodySize: nav.decodedBodySize || 0,
  };
  const urlContains = %q;
  const minStatus = %d;
  let resources = performance.getEntriesByType("resource") || [];
  if (urlContains) resources = resources.filter((r) => r.name && r.name.includes(urlContains));
  if (minStatus > 0) resources = resources.filter((r) => (r.responseStatus || 0) >= minStatus);
  resources = resources.slice().sort((a, b) => (b.duration || 0) - (a.duration || 0)).slice(0, %d);
  const items = resources.map((r) => ({
    url: r.name, initiatorType: r.initiatorType || "",
    durationMs: Math.round(r.duration || 0),
    transferSize: r.transferSize || 0,
    status: r.responseStatus || 0,
  }));
  const buf = window.__consolePerf || { lcp: null, cls: [], inp: [], longtasks: [], errors: ["buffer missing (page predates capture)"] };
  const clsTotal = buf.cls.reduce((s, e) => s + (e.value || 0), 0);
  return JSON.stringify({ timing, vitals: { lcp: buf.lcp, cls: { total: +clsTotal.toFixed(4), shifts: buf.cls }, inp: buf.inp, longtasks: buf.longtasks }, resources: items, bufferErrors: buf.errors });
})()`
