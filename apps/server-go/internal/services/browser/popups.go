package browser

import (
	"context"
	"fmt"
	"log/slog"
	"strings"
	"time"

	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/cdproto/target"
	"github.com/chromedp/chromedp"
)

const (
	// maxSessionTabs bounds what a page that keeps opening windows can add.
	maxSessionTabs = 10
	adoptTimeout   = 5 * time.Second
)

// syncTabs reconciles a session with the browser: tabs its pages opened are
// adopted, and tabs that closed themselves (a finished sign-in window) are
// dropped. Neither goes through this manager, so nothing else notices.
func (m *Manager) syncTabs(ctx context.Context, sessionID string) {
	m.mu.Lock()
	st := m.sessions[sessionID]
	chrome := m.chrome
	m.mu.Unlock()
	if st == nil || chrome == nil {
		return
	}
	st.syncMu.Lock()
	defer st.syncMu.Unlock()

	// Listed before the targets are, so a tab opened in between is never
	// mistaken for one that is gone.
	m.mu.Lock()
	known := make(map[target.ID]*tabEntry, len(st.tabs))
	for _, e := range st.tabs {
		if e.away == "" {
			known[target.ID(e.abTargetID)] = e
		}
	}
	m.mu.Unlock()
	if len(known) == 0 {
		return
	}
	var infos []*target.Info
	if err := runWithTimeout(ctx, func() error {
		listCtx, cancel := context.WithTimeout(chrome.ctx, adoptTimeout)
		defer cancel()
		var err error
		infos, err = chromedp.Targets(listCtx)
		return err
	}); err != nil {
		return
	}

	live := make(map[target.ID]bool, len(infos))
	m.mu.Lock()
	for _, info := range infos {
		live[info.TargetID] = true
		// The browser answers for every page, even one that is frozen.
		if e := known[info.TargetID]; e != nil && info.URL != "" {
			e.url, e.title = info.URL, targetTitle(info)
		}
	}
	m.mu.Unlock()
	for _, info := range infos {
		opener := known[info.OpenerID]
		if info.Type != "page" || opener == nil || known[info.TargetID] != nil {
			continue
		}
		m.adoptTab(chrome, sessionID, st, opener, info)
	}
	for id, e := range known {
		if live[id] {
			continue
		}
		if _, _, err := m.closeTab(sessionID, e.id); err == nil {
			m.addNote(st, fmt.Sprintf("Tab %s (%s) was closed by its page.", e.id, e.url))
		}
	}
}

// targetTitle is the page's title. Chromium shows the address in place of a
// missing one, which the page itself would not report.
func targetTitle(info *target.Info) string {
	bare := func(s string) string {
		_, rest, ok := strings.Cut(s, "://")
		if !ok {
			rest = s
		}
		return strings.TrimSuffix(rest, "/")
	}
	if bare(info.Title) == bare(info.URL) {
		return ""
	}
	return info.Title
}

func (m *Manager) adoptTab(chrome *chromium, sessionID string, st *sessionTabs, opener *tabEntry, info *target.Info) {
	m.mu.Lock()
	full := len(st.tabs) >= maxSessionTabs
	m.mu.Unlock()
	if full {
		closeCtx, cancel := context.WithTimeout(chrome.ctx, adoptTimeout)
		defer cancel()
		_, _ = cdp.Call(closeCtx, chromedp.FromContext(chrome.ctx).Browser, target.CloseTarget, target.CloseTargetParams{TargetID: info.TargetID})
		m.addNote(st, fmt.Sprintf("The page tried to open %s in a new tab, but %d tabs are already open, so it was closed.", info.URL, maxSessionTabs))
		return
	}
	entry, err := m.attachTab(chrome, sessionID, opener.id, info.TargetID, nil)
	if err != nil {
		slog.Warn("browser: could not adopt a tab opened by a page", "session", sessionID, "url", info.URL, "error", err)
		m.addNote(st, fmt.Sprintf("The page opened a new tab for %s, but it could not be attached and was closed.", info.URL))
		return
	}
	u, _ := m.refreshTabMeta(entry)
	for deadline := time.Now().Add(2 * time.Second); u == "about:blank" && time.Now().Before(deadline); {
		time.Sleep(100 * time.Millisecond)
		u, _ = m.refreshTabMeta(entry)
	}
	// The user just opened it, and has no other way to reach it: viewers show
	// the active tab.
	m.mu.Lock()
	follow := m.userInControlLocked(sessionID) && st.tabs[entry.id] == entry
	if follow {
		st.activeID = entry.id
	}
	m.mu.Unlock()
	if follow {
		m.addNote(st, fmt.Sprintf("While the user was in control, tab %s opened a new tab: %s (%s). It is the active tab now.", opener.id, entry.id, u))
		m.notifyTabsChanged(sessionID)
		return
	}
	m.addNote(st, fmt.Sprintf("Tab %s opened a new tab: %s (%s). You are still on %s; pass {tabId: %q} to act on the new one.", opener.id, entry.id, u, opener.id, entry.id))
	m.notifyTabsChanged(sessionID)
}

func (m *Manager) addNote(st *sessionTabs, note string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	st.notes = append(st.notes, note)
}

// focusTab brings the tab an action targets to the front. A tab opened by a
// page shares its opener's window, and Chromium throttles whichever is behind.
func (m *Manager) focusTab(ctx context.Context, sessionID, tabID string) {
	entry, err := m.pickTab(sessionID, tabID)
	if err != nil {
		return
	}
	m.mu.Lock()
	st := m.sessions[sessionID]
	if st == nil || st.frontID == entry.id || len(st.tabs) < 2 {
		m.mu.Unlock()
		return
	}
	st.frontID = entry.id
	m.mu.Unlock()
	ctx, cancel := context.WithTimeout(ctx, 2*time.Second)
	defer cancel()
	_ = runWithTimeout(ctx, func() error {
		return chromedp.Do(entry.ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
			_, err := cdp.Call(c, t, page.BringToFront, cdp.Empty{})
			return err
		}))
	})
	m.notifyTabsChanged(sessionID)
}
