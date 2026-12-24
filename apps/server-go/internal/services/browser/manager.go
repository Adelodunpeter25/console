// Package browser provides a server-side headless Chromium backend for
// tools.BrowserHandler, removing the dependency on a connected desktop app.
package browser

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sync"
	"time"

	"github.com/chromedp/cdproto/browser"
	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/chromedp"
	"github.com/chromedp/chromedp/remote"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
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
	// Proxy, when set, returns the proxy Chromium starts with; empty is direct.
	Proxy          func() string
	cdpSeq         int
	cdpPortValue   int
	userDataDir    string
	tempProfileDir string
	allocCtx       context.Context
	allocCancel    context.CancelFunc
	browserCtx     context.Context
	browserStop    context.CancelFunc
	sessions       map[string]*sessionTabs
	controls       map[string]*control
	nextTabSeq     int
	closed         bool
}

// NewManager creates a browser manager with a persistent profile directory.
// Chromium is started lazily on first use.
func NewManager() *Manager {
	return NewManagerWithDir(filepath.Join(utils.ProjectsDir(), "browser-profile"))
}

// NewManagerWithDir creates a browser manager using userDataDir for Chromium's
// persistent profile (empty uses a temporary profile).
func NewManagerWithDir(userDataDir string) *Manager {
	return &Manager{
		userDataDir: userDataDir,
		sessions:    map[string]*sessionTabs{},
	}
}

// HandlerFor returns a tools.BrowserHandler bound to sessionID.
func (m *Manager) HandlerFor(sessionID string) tools.BrowserHandler {
	return func(ctx context.Context, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
		return m.handle(ctx, sessionID, req)
	}
}

// DropSession closes all tabs owned by sessionID.
// notifyTabsChanged fires the tab-change hook outside the lock.
func (m *Manager) notifyTabsChanged(sessionID string) {
	fn := m.OnTabsChanged
	if fn != nil {
		fn(sessionID)
	}
}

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
	tempProfile := m.tempProfileDir
	m.tempProfileDir = ""
	sessions := m.sessions
	m.sessions = map[string]*sessionTabs{}
	browserCtx := m.browserCtx
	browserStop := m.browserStop
	allocCancel := m.allocCancel
	m.browserStop = nil
	m.allocCancel = nil
	m.browserCtx = nil
	m.allocCtx = nil
	m.mu.Unlock()

	for _, st := range sessions {
		for _, tab := range st.tabs {
			m.stopStream(tab)
			m.abCloseSession(context.Background(), tab)
			tab.cancel()
		}
	}
	if browserCtx != nil {
		closeCtx, cancel := context.WithTimeout(browserCtx, 3*time.Second)
		_, _ = chromedp.Run(closeCtx, chromedp.Action[struct{}](func(ctx context.Context, t *chromedp.Target) (struct{}, error) {
			return cdp.Call(ctx, t, browser.Close, struct{}{})
		}))
		cancel()
	}
	if browserStop != nil {
		browserStop()
	}
	if allocCancel != nil {
		allocCancel()
	}
	if tempProfile != "" {
		_ = os.RemoveAll(tempProfile)
	}
}

func (m *Manager) ensureBrowser() (context.Context, error) {
	m.mu.Lock()
	if m.closed {
		m.mu.Unlock()
		return nil, errors.New("browser manager is closed")
	}
	if m.browserCtx != nil && m.browserCtx.Err() == nil {
		m.mu.Unlock()
		return m.browserCtx, nil
	}
	defer m.mu.Unlock()

	bin, err := findBrowserBinary()
	if err != nil {
		return nil, err
	}

	// A fixed loopback debugging port lets agent-browser attach over CDP
	// when it is installed; chromedp then connects over the same websocket.
	// The port lives as long as this manager's browser does.
	cdpPort := 9222 + m.cdpSeq
	m.cdpSeq++
	opts := append(chromedp.DefaultExecAllocatorOptions[:],
		remote.WebSocket,
		chromedp.ExecPath(bin),
		chromedp.Flag("remote-debugging-port", fmt.Sprint(cdpPort)),
		chromedp.Flag("remote-debugging-address", "127.0.0.1"),
		chromedp.Flag("headless", "new"),
		chromedp.Flag("no-sandbox", true),
		chromedp.Flag("disable-dev-shm-usage", true),
		chromedp.Flag("disable-gpu", true),
		chromedp.Flag("disable-blink-features", "AutomationControlled"),
		chromedp.UserAgent(stealthUserAgent),
		chromedp.WindowSize(1280, 800),
	)
	profileDir := m.userDataDir
	if profileDir != "" {
		if err := os.MkdirAll(profileDir, 0o700); err != nil {
			return nil, fmt.Errorf("failed to create browser profile dir: %w", err)
		}
		reclaimProfile(profileDir)
	} else {
		profileDir, err = os.MkdirTemp("", "console-browser-profile-")
		if err != nil {
			return nil, fmt.Errorf("failed to create temporary browser profile dir: %w", err)
		}
	}
	if m.userDataDir == "" {
		m.tempProfileDir = profileDir
	}
	opts = append(opts, chromedp.UserDataDir(profileDir))
	if m.Proxy != nil {
		if proxy := m.Proxy(); proxy != "" {
			// QUIC and WebRTC use UDP, which would skip the proxy. These are
			// launch flags, so they apply even while the proxy goes direct.
			opts = append(opts,
				chromedp.ProxyServer(proxy),
				chromedp.Flag("disable-quic", true),
				chromedp.Flag("force-webrtc-ip-handling-policy", "disable_non_proxied_udp"),
			)
		}
	}
	m.cdpPortValue = cdpPort
	allocCtx, allocCancel := chromedp.NewExecAllocator(context.Background(), opts...)
	browserCtx, browserStop := chromedp.NewContext(allocCtx)
	if err := chromedp.Do(browserCtx); err != nil {
		browserStop()
		allocCancel()
		if m.userDataDir == "" {
			_ = os.RemoveAll(profileDir)
		}
		return nil, fmt.Errorf("failed to start headless browser (%s): %w", bin, err)
	}

	m.allocCtx = allocCtx
	m.allocCancel = allocCancel
	m.browserCtx = browserCtx
	m.browserStop = browserStop
	return m.browserCtx, nil
}
