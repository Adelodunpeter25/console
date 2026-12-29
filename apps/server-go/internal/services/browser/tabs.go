package browser

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"sync"
	"time"

	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/network"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/cdproto/runtime"
	"github.com/chromedp/cdproto/target"
	"github.com/chromedp/chromedp"
)

type tabEntry struct {
	// view is the page size behind the latest frame, for placing input.
	viewMu       sync.Mutex
	viewW, viewH float64

	id     string
	ctx    context.Context
	cancel context.CancelFunc
	url    string
	title  string
	// cdpPort is the loopback debugging port of the Chromium this tab
	// lives in; agent-browser attaches here when installed.
	cdpPort int
	// abTargetID is this tab's CDP target id; agent-browser binds its
	// per-tab session to it (tab <targetId>) before acting, so parallel
	// tabs never adopt each other's pages.
	abTargetID string
	abMu       sync.Mutex
	abBound    bool
	abLastSig  string
	// driverRefs is set while the latest snapshot came from driver.js. The
	// two backends number refs independently, so a ref only means something
	// to the one that issued it.
	driverRefs bool

	dialogMu    sync.Mutex
	dialogNotes []string
	acceptNext  bool

	// openerID is the tab whose page opened this one, empty otherwise.
	openerID string

	// away says why the tab has no page behind it (awayIdle, awayCrashed),
	// empty for a live tab. It never changes: reopening makes a new entry.
	away     string
	reopenMu sync.Mutex

	// docStatus holds the statuses of documents still loading, by loader;
	// the main frame's becomes status once that document commits.
	navMu     sync.Mutex
	docStatus map[cdp.LoaderID]int
	status    int

	streamMu sync.Mutex
	stream   *tabStream

	// debug holds this tab's network/console history; nil until attach.
	debug *debugLog
}

// TabRow is the wire shape of one open agent browser tab.
type TabRow = tabRow

type sessionTabs struct {
	tabs     map[string]*tabEntry
	order    []string
	activeID string
	// frontID is the tab last brought to the front, empty when unknown.
	frontID string
	notes   []string
	// usedAt is when the agent last used, or a viewer last watched, a tab.
	usedAt  time.Time
	viewers int
	// syncMu keeps two syncs from adopting the same tab twice.
	syncMu sync.Mutex
}

// kernelTabRow is a tab as the browser kernel sees it, with the details the
// app's tab list has no use for.
type kernelTabRow struct {
	tabRow
	Opener string `json:"opener,omitempty"`
	Status int    `json:"status,omitempty"`
}

type tabRow struct {
	ID     string `json:"id"`
	URL    string `json:"url"`
	Title  string `json:"title"`
	Active bool   `json:"active"`
}

func (m *Manager) sessionLocked(sessionID string) *sessionTabs {
	st, ok := m.sessions[sessionID]
	if !ok {
		st = &sessionTabs{tabs: map[string]*tabEntry{}, usedAt: time.Now()}
		m.sessions[sessionID] = st
	}
	return st
}

func (m *Manager) newTab(ctx context.Context, sessionID string) (*tabEntry, error) {
	chrome, release, err := m.useBrowser(ctx)
	if err != nil {
		return nil, err
	}
	defer release()
	entry, err := m.attachTab(chrome, sessionID, "", "", nil)
	if err != nil {
		return nil, err
	}
	m.mu.Lock()
	if st := m.sessions[sessionID]; st != nil {
		st.activeID = entry.id
	}
	m.mu.Unlock()
	m.notifyTabsChanged(sessionID)
	return entry, nil
}

// attachTab registers a browser tab with the session: the existing one named
// by targetID, or a fresh one when that is empty. It takes the place of
// replace, a tab that was put away, when that is set.
func (m *Manager) attachTab(chrome *chromium, sessionID, openerID string, targetID target.ID, replace *tabEntry) (*tabEntry, error) {
	entry := &tabEntry{url: "about:blank", title: "New Tab", openerID: openerID, debug: newDebugLog()}
	opts := []chromedp.ContextOption{chromedp.WithListener(entry.onEvent)}
	if targetID != "" {
		opts = append(opts, chromedp.WithTargetID(targetID))
	}
	entry.ctx, entry.cancel = chromedp.NewContext(chrome.ctx, opts...)
	// Not derived from entry.ctx: the first command's context is the one the
	// tab lives on, so a timeout there would end the tab with it.
	initCtx, initCancel := context.WithTimeout(context.Background(), defaultActionTimeout)
	if targetID != "" {
		initCtx, initCancel = context.WithTimeout(context.Background(), adoptTimeout)
	}
	defer initCancel()
	attached := ""
	if err := runWithTimeout(initCtx, func() error {
		return chromedp.Do(entry.ctx, chromedp.Func(func(ctx context.Context, t *chromedp.Target) error {
			attached = string(t.TargetID)
			_, err := cdp.Call(ctx, t, page.AddScriptToEvaluateOnNewDocument, page.AddScriptToEvaluateOnNewDocumentParams{
				Source: driverInitScript,
			})
			return err
		}))
	}); err != nil {
		entry.cancel()
		return nil, fmt.Errorf("failed to initialize browser tab: %w", err)
	}
	entry.abTargetID = attached

	m.mu.Lock()
	defer m.mu.Unlock()
	if m.closed {
		entry.cancel()
		return nil, errManagerClosed
	}
	if m.chrome != chrome {
		entry.cancel()
		return nil, errors.New("the browser stopped while the tab was opening")
	}
	entry.cdpPort = chrome.port
	if replace != nil {
		st := m.sessions[sessionID]
		if st == nil || st.tabs[replace.id] != replace {
			entry.cancel()
			return nil, fmt.Errorf("tab %s was closed", replace.id)
		}
		entry.id, entry.url, entry.title = replace.id, replace.url, replace.title
		st.tabs[entry.id] = entry
		st.frontID = ""
		return entry, nil
	}
	m.nextTabSeq++
	entry.id = fmt.Sprintf("tab-%d", m.nextTabSeq)
	st := m.sessionLocked(sessionID)
	st.tabs[entry.id] = entry
	st.order = append(st.order, entry.id)
	st.frontID = ""
	return entry, nil
}

func (e *tabEntry) setViewSize(width, height float64) {
	e.viewMu.Lock()
	defer e.viewMu.Unlock()
	e.viewW, e.viewH = width, height
}

func (e *tabEntry) viewSize() (float64, float64) {
	e.viewMu.Lock()
	defer e.viewMu.Unlock()
	if e.viewW <= 0 || e.viewH <= 0 {
		return screencastWidth, screencastHeight
	}
	return e.viewW, e.viewH
}

// onEvent runs on the tab's message loop, so it must not block or send
// commands. Network/console events only append to the debug buffer;
// chromedp enables those domains at attach, so capture starts
// before the first navigation and survives either backend.
func (e *tabEntry) onEvent(ev any) {
	now := time.Now()
	switch ev := ev.(type) {
	case *page.EventJavascriptDialogOpening:
		e.answerDialog(ev)
	case *network.EventRequestWillBeSent:
		if e.debug != nil {
			e.debug.onRequestWillBeSent(ev)
		}
	case *network.EventResponseReceived:
		if e.debug != nil {
			e.debug.onResponseReceived(ev)
		}
		if ev.Type != network.ResourceTypeDocument || ev.Response == nil {
			return
		}
		e.navMu.Lock()
		if e.docStatus == nil {
			e.docStatus = map[cdp.LoaderID]int{}
		}
		e.docStatus[ev.LoaderID] = int(ev.Response.Status)
		e.navMu.Unlock()
	case *network.EventLoadingFinished:
		if e.debug != nil {
			e.debug.onLoadingFinished(ev, now)
		}
	case *network.EventLoadingFailed:
		if e.debug != nil {
			e.debug.onLoadingFailed(ev, now)
		}
	case *network.EventWebSocketCreated:
		if e.debug != nil {
			e.debug.onWebSocketCreated(ev, now)
		}
	case *network.EventWebSocketClosed:
		if e.debug != nil {
			e.debug.onWebSocketClosed(ev, now)
		}
	case *runtime.EventConsoleAPICalled:
		if e.debug != nil {
			e.debug.onConsoleCalled(ev, now)
		}
	case *runtime.EventExceptionThrown:
		if e.debug != nil {
			e.debug.onException(ev, now)
		}
	case *page.EventFrameNavigated:
		if ev.Frame == nil || ev.Frame.ParentID != "" {
			return
		}
		e.navMu.Lock()
		defer e.navMu.Unlock()
		e.status = e.docStatus[ev.Frame.LoaderID]
		e.docStatus = nil
	}
}

// httpStatus is the status of the document the tab shows, 0 when unknown.
func (e *tabEntry) httpStatus() int {
	e.navMu.Lock()
	defer e.navMu.Unlock()
	return e.status
}

// watchedTab finds a tab for a viewer. Unlike pickTab it leaves the agent's
// target alone: watching must not steer the agent.
func (m *Manager) watchedTab(sessionID, tabID string) (*tabEntry, error) {
	m.mu.Lock()
	st := m.sessions[sessionID]
	if st != nil {
		if entry, ok := st.tabs[strings.TrimSpace(tabID)]; ok {
			m.mu.Unlock()
			return entry, nil
		}
	}
	m.mu.Unlock()
	if strings.TrimSpace(tabID) != "" {
		return nil, fmt.Errorf("no browser tab with id %q in this session", tabID)
	}
	return m.pickTab(sessionID, "")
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

	m.stopStream(entry)
	m.abCloseSession(context.Background(), entry)
	entry.cancel()
	m.notifyTabsChanged(sessionID)
	return entry, nextID, nil
}

// TabsSnapshot returns the session's open tabs from cached metadata, without
// a CDP round-trip, so clients can refresh cheaply on a browser_tabs push.
// Tabs lost in a crash are left out until the agent opens them again.
func (m *Manager) TabsSnapshot(sessionID string) []TabRow {
	return m.tabRows(sessionID, false)
}

func (m *Manager) tabRows(sessionID string, withCrashed bool) []TabRow {
	m.mu.Lock()
	st := m.sessions[sessionID]
	if st == nil {
		m.mu.Unlock()
		return nil
	}
	rows := make([]TabRow, 0, len(st.order))
	for _, id := range st.order {
		e, ok := st.tabs[id]
		if !ok || (e.away == awayCrashed && !withCrashed) {
			continue
		}
		rows = append(rows, TabRow{ID: e.id, URL: e.url, Title: e.title, Active: e.id == st.activeID})
	}
	m.mu.Unlock()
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

func formatTabHeader(id, title, url string) string {
	return fmt.Sprintf("Tab: %s\nTitle: %s\nURL: %s", id, title, url)
}

func (m *Manager) kernelTabs(sessionID string) []kernelTabRow {
	rows := m.tabRows(sessionID, true)
	out := make([]kernelTabRow, 0, len(rows))
	m.mu.Lock()
	defer m.mu.Unlock()
	st := m.sessions[sessionID]
	for _, row := range rows {
		k := kernelTabRow{tabRow: row}
		if st != nil && st.tabs[row.ID] != nil {
			k.Opener = st.tabs[row.ID].openerID
			k.Status = st.tabs[row.ID].httpStatus()
		}
		out = append(out, k)
	}
	return out
}
