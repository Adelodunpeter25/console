package browser

import (
	"context"
	"fmt"
	"log/slog"
	"strings"
	"time"

	"github.com/chromedp/chromedp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

// Leftover pages and browsers hold far more memory than the server itself.
// Variables so a benchmark can shorten them.
var (
	// agentBrowserIdle and previewBrowserIdle are how long a browser without
	// tabs keeps running.
	agentBrowserIdle   = 10 * time.Minute
	previewBrowserIdle = 5 * time.Minute
	// tabIdle is how long a chat's browser may go unused and unwatched before
	// its tabs are put away; typedTabIdle is that for a page with typed text.
	tabIdle      = 2 * time.Hour
	typedTabIdle = 24 * time.Hour
	idleCheck    = time.Minute
)

// reopenTimeout bounds loading the page of a tab that was put away.
const reopenTimeout = 15 * time.Second

const (
	awayIdle    = "idle"
	awayCrashed = "crashed"
)

// putAway returns a stand-in for the tab with no page behind it. It keeps the
// id and address, so the tab can open again as the same one.
func (e *tabEntry) putAway(why string) *tabEntry {
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	return &tabEntry{id: e.id, url: e.url, title: e.title, openerID: e.openerID, away: why, ctx: ctx, cancel: cancel}
}

// watch follows one browser until it ends: it notices a crash, puts away tabs
// nobody uses, and stops the browser once it has none left.
func (m *Manager) watch(chrome *chromium) {
	defer crashreport.Recover()
	tick := time.NewTicker(idleCheck)
	defer tick.Stop()
	for {
		select {
		case <-chrome.ctx.Done():
			m.lost(chrome)
			return
		case <-tick.C:
			m.putAwayIdleTabs()
			if m.stopIfIdle(chrome) {
				return
			}
		}
	}
}

// markUsed restarts a chat's idle time.
func (m *Manager) markUsed(sessionID string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if st := m.sessions[sessionID]; st != nil {
		st.usedAt = time.Now()
	}
}

func (m *Manager) idleLocked(sessionID string, st *sessionTabs) time.Duration {
	if c := m.controls[sessionID]; st.viewers > 0 || (c != nil && c.holder != "") {
		return 0
	}
	return time.Since(st.usedAt)
}

func (m *Manager) putAwayIdleTabs() {
	type idleTab struct {
		sessionID string
		st        *sessionTabs
		entry     *tabEntry
		longIdle  bool
	}
	var due []idleTab
	m.mu.Lock()
	for sessionID, st := range m.sessions {
		idle := m.idleLocked(sessionID, st)
		if idle < tabIdle {
			continue
		}
		for _, e := range st.tabs {
			if e.away == "" {
				due = append(due, idleTab{sessionID, st, e, idle >= typedTabIdle})
			}
		}
	}
	m.mu.Unlock()
	for _, tab := range due {
		if !tab.longIdle && hasTypedText(tab.entry) {
			continue
		}
		m.refreshTabMeta(tab.entry)
		m.mu.Lock()
		unused := m.sessions[tab.sessionID] == tab.st && tab.st.tabs[tab.entry.id] == tab.entry && m.idleLocked(tab.sessionID, tab.st) >= tabIdle
		if unused {
			tab.st.tabs[tab.entry.id] = tab.entry.putAway(awayIdle)
		}
		m.mu.Unlock()
		if unused {
			m.abCloseSession(context.Background(), tab.entry)
			tab.entry.cancel()
			slog.Info("browser: put away an idle tab", "session", tab.sessionID, "tab", tab.entry.id)
		}
	}
}

// hasTypedText reports whether anything was typed or chosen on the page since it
// loaded, which loading it again would lose.
func hasTypedText(e *tabEntry) bool {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	typed := false
	_ = runWithTimeout(ctx, func() error {
		v, err := chromedp.Run(e.ctx, chromedp.Evaluate[bool]("Boolean(window.__consoleTyped)"))
		if err == nil && ctx.Err() == nil {
			typed = v
		}
		return err
	})
	return typed
}

// stopIfIdle stops a browser that has had no tabs for a while.
func (m *Manager) stopIfIdle(chrome *chromium) bool {
	m.mu.Lock()
	for _, st := range m.sessions {
		for _, e := range st.tabs {
			if e.away == "" {
				m.idleSince = time.Now()
			}
		}
	}
	if m.chrome != chrome || m.change != nil || m.closed || m.opening > 0 || time.Since(m.idleSince) < m.idleStop {
		m.mu.Unlock()
		return false
	}
	// Anyone who needs the browser from here on waits for the stop to finish:
	// two browsers cannot share a profile.
	change := &browserChange{done: make(chan struct{})}
	m.change = change
	m.mu.Unlock()

	defer func() {
		m.mu.Lock()
		m.change = nil
		close(change.done)
		m.mu.Unlock()
	}()
	if m.userDataDir != "" {
		saved, err := saveCookies(chrome)
		m.mu.Lock()
		m.savedCookies = saved
		closing := m.closed
		m.mu.Unlock()
		if err != nil && !closing {
			slog.Warn("browser: kept an idle browser running, its sign-ins could not be saved", "error", err)
			return false
		}
	}
	m.mu.Lock()
	m.chrome = nil
	m.mu.Unlock()
	chrome.shutdown(idleCloseTimeout)
	slog.Info("browser: stopped an idle browser")
	return true
}

// reopenTab gives a tab that was put away a page again, under the same id. It
// does not load the old address; loadTab does.
func (m *Manager) reopenTab(ctx context.Context, sessionID string, old *tabEntry) (entry *tabEntry, reopened bool, err error) {
	old.reopenMu.Lock()
	defer old.reopenMu.Unlock()
	m.mu.Lock()
	st := m.sessions[sessionID]
	var current *tabEntry
	if st != nil {
		current = st.tabs[old.id]
	}
	m.mu.Unlock()
	if current == nil {
		return nil, false, fmt.Errorf("no browser tab with id %q in this session", old.id)
	}
	if current != old {
		return current, false, nil
	}
	chrome, release, err := m.useBrowser(ctx)
	if err != nil {
		return nil, false, err
	}
	defer release()
	entry, err = m.attachTab(chrome, sessionID, old.openerID, "", old)
	if err != nil {
		return nil, false, err
	}
	why := "The browser had stopped unexpectedly"
	if old.away == awayIdle {
		why = "This chat's browser had gone unused for hours and was closed to save memory"
	}
	m.addNote(st, fmt.Sprintf("%s, so tab %s was opened again. Anything typed or chosen on its page before is gone.", why, entry.id))
	return entry, true, nil
}

// loadTab opens the address a reopened tab had.
func (m *Manager) loadTab(ctx context.Context, sessionID string, entry *tabEntry, address string) {
	address, err := navigableURL(address)
	if err != nil || strings.EqualFold(address, "about:blank") {
		return
	}
	ctx, cancel := context.WithTimeout(ctx, reopenTimeout)
	defer cancel()
	err = runWithTimeout(ctx, func() error {
		return chromedp.Do(entry.ctx, chromedp.Navigate(address), chromedp.WaitReady(chromedp.CSS("body")))
	})
	if err != nil {
		m.mu.Lock()
		st := m.sessions[sessionID]
		m.mu.Unlock()
		if st != nil {
			m.addNote(st, fmt.Sprintf("Tab %s could not load %s again: %v", entry.id, address, err))
		}
	}
	m.refreshTabMeta(entry)
	m.notifyTabsChanged(sessionID)
}

// readyTab makes sure the tab an action targets has a page behind it.
func (m *Manager) readyTab(ctx context.Context, sessionID, tabID string) error {
	old, err := m.pickTab(sessionID, tabID)
	if err != nil || old.away == "" {
		return nil // The action itself reports a missing tab.
	}
	entry, reopened, err := m.reopenTab(ctx, sessionID, old)
	if err != nil {
		return err
	}
	if reopened {
		m.loadTab(ctx, sessionID, entry, old.url)
	}
	return nil
}
