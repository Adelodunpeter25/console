package browser

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"sync"
	"time"

	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/chromedp"
)

type tabEntry struct {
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

	streamMu sync.Mutex
	stream   *tabStream
}

// TabRow is the wire shape of one open agent browser tab.
type TabRow = tabRow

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
	var targetID string
	if err := chromedp.Do(tabCtx, chromedp.Func(func(ctx context.Context, t *chromedp.Target) error {
		targetID = string(t.TargetID)
		_, err := cdp.Call(ctx, t, page.AddScriptToEvaluateOnNewDocument, page.AddScriptToEvaluateOnNewDocumentParams{
			Source: driverInitScript,
		})
		return err
	})); err != nil {
		tabCancel()
		return nil, fmt.Errorf("failed to initialize browser tab: %w", err)
	}

	entry := &tabEntry{
		ctx:        tabCtx,
		cancel:     tabCancel,
		url:        "about:blank",
		title:      "New Tab",
		abTargetID: targetID,
	}
	if err := entry.answerDialogs(); err != nil {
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
	entry.id = id
	entry.cdpPort = m.cdpPortValue
	st := m.sessionLocked(sessionID)
	st.tabs[id] = entry
	st.order = append(st.order, id)
	st.activeID = id
	m.mu.Unlock()
	m.notifyTabsChanged(sessionID)
	m.mu.Lock()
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

	m.stopStream(entry)
	m.abCloseSession(context.Background(), entry)
	entry.cancel()
	m.notifyTabsChanged(sessionID)
	return entry, nextID, nil
}

// TabsSnapshot returns the session's open tabs from cached metadata, without
// a CDP round-trip, so clients can refresh cheaply on a browser_tabs push.
func (m *Manager) TabsSnapshot(sessionID string) []TabRow {
	m.mu.Lock()
	st := m.sessions[sessionID]
	if st == nil {
		m.mu.Unlock()
		return nil
	}
	rows := make([]TabRow, 0, len(st.order))
	for _, id := range st.order {
		e, ok := st.tabs[id]
		if !ok {
			continue
		}
		rows = append(rows, TabRow{ID: e.id, URL: e.url, Title: e.title, Active: e.id == st.activeID})
	}
	m.mu.Unlock()
	return rows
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

func formatTabHeader(id, title, url string) string {
	return fmt.Sprintf("Tab: %s\nTitle: %s\nURL: %s", id, title, url)
}
