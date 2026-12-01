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

	"github.com/chromedp/chromedp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Manager owns a shared headless Chromium instance and per-session tab state.
type Manager struct {
	mu          sync.Mutex
	userDataDir string
	allocCtx    context.Context
	allocCancel context.CancelFunc
	browserCtx  context.Context
	browserStop context.CancelFunc
	sessions    map[string]*sessionTabs
	nextTabSeq  int
	closed      bool
}

// NewManager creates a browser manager with a persistent profile directory.
// Chromium is started lazily on first use.
func NewManager() *Manager {
	return NewManagerWithDir(filepath.Join(utils.ConsoleStorageDir(), "browser-profile"))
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
			tab.cancel()
		}
	}
	if browserCtx != nil {
		closeCtx, cancel := context.WithTimeout(browserCtx, 3*time.Second)
		_ = chromedp.Cancel(closeCtx)
		cancel()
	}
	if browserStop != nil {
		browserStop()
	}
	if allocCancel != nil {
		allocCancel()
	}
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
	if m.userDataDir != "" {
		if err := os.MkdirAll(m.userDataDir, 0o700); err != nil {
			return nil, fmt.Errorf("failed to create browser profile dir: %w", err)
		}
		opts = append(opts, chromedp.UserDataDir(m.userDataDir))
	}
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
