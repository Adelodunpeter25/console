// Package browser provides a server-side headless Chromium backend for
// tools.BrowserHandler, removing the dependency on a connected desktop app.
package browser

import (
	"context"
	"sync"
	"time"

	"github.com/chromedp/cdproto/network"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// stealthUserAgent matches a current desktop Chrome build. The default
// chromedp UA announces HeadlessChrome, which bot checks treat as a signal.
const stealthUserAgent = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36"

// Manager owns a shared headless Chromium instance and per-session tab state.
type Manager struct {
	mu sync.Mutex
	// OnTabsChanged, when set, fires after a session's tab set or active
	// tab changes. The run service wires it to a silent browser_tabs
	// notification so clients refresh once instead of polling.
	OnTabsChanged func(sessionID string)
	// OnHandBack fires when the viewer in control hands the browser back.
	OnHandBack func(sessionID string)
	// Proxy, when set, returns the proxy Chromium starts with; empty is direct.
	Proxy func() string

	userDataDir string
	idleStop    time.Duration

	chrome *chromium
	// change is the start or stop under way, nil when there is none.
	change *browserChange
	// opening counts callers about to use the browser before they have a tab.
	opening   int
	idleSince time.Time
	// savedCookies holds the sign-ins that end with the browser while it is
	// stopped for being idle. Memory only: they are secrets.
	savedCookies []*network.CookieParam

	sessions   map[string]*sessionTabs
	controls   map[string]*control
	nextTabSeq int
	closed     bool
}

// NewManager creates a browser manager with a persistent profile directory.
// Chromium is started lazily on first use.
func NewManager() *Manager {
	return NewManagerWithDir(defaultProfileDir())
}

// NewManagerWithDir creates a browser manager using userDataDir for Chromium's
// persistent profile (empty uses a temporary profile).
func NewManagerWithDir(userDataDir string) *Manager {
	idleStop := agentBrowserIdle
	if userDataDir == "" {
		idleStop = previewBrowserIdle
	}
	return &Manager{
		userDataDir: userDataDir,
		idleStop:    idleStop,
		sessions:    map[string]*sessionTabs{},
	}
}

// HandlerFor returns a tools.BrowserHandler bound to sessionID.
func (m *Manager) HandlerFor(sessionID string) tools.BrowserHandler {
	return func(ctx context.Context, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
		return m.handle(ctx, sessionID, req)
	}
}

// notifyTabsChanged fires the tab-change hook outside the lock.
func (m *Manager) notifyTabsChanged(sessionID string) {
	fn := m.OnTabsChanged
	if fn != nil {
		fn(sessionID)
	}
}

// DropSession closes all tabs owned by sessionID.
func (m *Manager) DropSession(sessionID string) {
	m.mu.Lock()
	st := m.sessions[sessionID]
	delete(m.sessions, sessionID)
	if c := m.controls[sessionID]; c != nil {
		c.set("")
		delete(m.controls, sessionID)
	}
	m.mu.Unlock()
	if st == nil {
		return
	}
	for _, tab := range st.tabs {
		m.stopStream(tab)
		m.abCloseSession(context.Background(), tab)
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
	chrome, change := m.chrome, m.change
	m.chrome = nil
	m.mu.Unlock()

	for _, st := range sessions {
		for _, tab := range st.tabs {
			m.stopStream(tab)
			m.abCloseSession(context.Background(), tab)
			tab.cancel()
		}
	}
	if change != nil {
		// Whoever is starting or stopping the browser ends it.
		select {
		case <-change.done:
		case <-time.After(closeTimeout):
		}
	} else if chrome != nil {
		chrome.shutdown(closeTimeout)
	}
}
