package browser

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net/url"
	"os"
	"strconv"
	"time"

	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/network"
	"github.com/chromedp/cdproto/storage"
	"github.com/chromedp/chromedp"
	"github.com/chromedp/chromedp/remote"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

const (
	// closeTimeout is short because a supervisor may kill a server that takes
	// long to stop. An idle browser gets longer to write its profile.
	closeTimeout     = 3 * time.Second
	idleCloseTimeout = 15 * time.Second
	cookieTimeout    = 10 * time.Second
	dialTimeout      = 10 * time.Second
)

var errManagerClosed = errors.New("browser manager is closed")

// chromium is one running browser process.
type chromium struct {
	ctx       context.Context
	stop      context.CancelFunc
	stopAlloc context.CancelFunc
	// port is the loopback debugging port, which agent-browser attaches to.
	port    int
	tempDir string
}

// browserChange is a start or stop under way. err is set before done closes.
type browserChange struct {
	done chan struct{}
	err  error
}

// shutdown lets the browser write its profile and exit, and kills it if that
// takes longer than timeout.
func (c *chromium) shutdown(timeout time.Duration) {
	ctx, cancel := context.WithTimeout(c.ctx, timeout)
	defer cancel()
	_ = chromedp.Cancel(ctx)
	c.release()
}

// release frees what a stopped browser leaves behind.
func (c *chromium) release() {
	c.stop()
	c.stopAlloc()
	if c.tempDir != "" {
		_ = os.RemoveAll(c.tempDir)
	}
}

// useBrowser returns the running browser, starting it when needed. It is not
// stopped for being idle until the returned func is called.
func (m *Manager) useBrowser(ctx context.Context) (*chromium, func(), error) {
	for {
		m.noticeLoss()
		m.mu.Lock()
		if m.closed {
			m.mu.Unlock()
			return nil, nil, errManagerClosed
		}
		if m.change == nil && m.chrome != nil {
			chrome := m.chrome
			m.opening++
			m.mu.Unlock()
			return chrome, func() {
				m.mu.Lock()
				defer m.mu.Unlock()
				m.opening--
				m.idleSince = time.Now()
			}, nil
		}
		change := m.change
		if change == nil {
			change = &browserChange{done: make(chan struct{})}
			m.change = change
			go m.start(change)
		}
		m.mu.Unlock()
		select {
		case <-change.done:
			if change.err != nil {
				return nil, nil, change.err
			}
		case <-ctx.Done():
			return nil, nil, fmt.Errorf("the browser is still starting: %w", ctx.Err())
		}
	}
}

// start runs without the lock, so chats that do not need the browser carry on.
func (m *Manager) start(change *browserChange) {
	defer crashreport.Recover()
	chrome, err := m.launch()
	m.mu.Lock()
	saved := m.savedCookies
	m.mu.Unlock()
	if err == nil && len(saved) > 0 {
		restoreCookies(chrome, saved)
	}
	m.mu.Lock()
	if err == nil && m.closed {
		m.mu.Unlock()
		chrome.shutdown(closeTimeout)
		m.mu.Lock()
		err = errManagerClosed
	}
	if err == nil {
		m.chrome = chrome
		m.savedCookies = nil
		m.idleSince = time.Now()
		go m.watch(chrome)
	}
	change.err = err
	m.change = nil
	close(change.done)
	m.mu.Unlock()
}

func (m *Manager) launch() (*chromium, error) {
	bin, err := findBrowserBinary()
	if err != nil {
		return nil, err
	}
	chrome := &chromium{}
	opts := append(chromedp.DefaultExecAllocatorOptions[:],
		remote.WebSocket,
		chromedp.ExecPath(bin),
		// Chromium picks a free port: a second browser asking for a taken one
		// may never start.
		chromedp.Flag("remote-debugging-port", "0"),
		chromedp.Flag("remote-debugging-address", "127.0.0.1"),
		chromedp.Flag("headless", "new"),
		chromedp.Flag("no-sandbox", true),
		chromedp.Flag("disable-dev-shm-usage", true),
		chromedp.Flag("disable-gpu", true),
		chromedp.Flag("disable-blink-features", "AutomationControlled"),
		// chromedp turns these off. A page hidden behind another should not
		// run at full speed; the one in use is brought to the front.
		chromedp.Flag("disable-background-timer-throttling", false),
		chromedp.Flag("disable-renderer-backgrounding", false),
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
		profileDir, err = os.MkdirTemp("", tempProfilePrefix)
		if err != nil {
			return nil, fmt.Errorf("failed to create temporary browser profile dir: %w", err)
		}
		chrome.tempDir = profileDir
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
	opts = append(opts, chromedp.WithDialer(func(ctx context.Context, wsURL string) (chromedp.Transport, error) {
		if u, err := url.Parse(wsURL); err == nil {
			chrome.port, _ = strconv.Atoi(u.Port())
		}
		ctx, cancel := context.WithTimeout(ctx, dialTimeout)
		defer cancel()
		conn, err := remote.DialContext(ctx, wsURL)
		if err != nil {
			return nil, err
		}
		return conn, nil
	}))
	allocCtx, stopAlloc := chromedp.NewExecAllocator(context.Background(), opts...)
	chrome.stopAlloc = stopAlloc
	chrome.ctx, chrome.stop = chromedp.NewContext(allocCtx)
	if err := chromedp.Do(chrome.ctx); err != nil {
		chrome.release()
		return nil, fmt.Errorf("failed to start headless browser (%s): %w", bin, err)
	}
	return chrome, nil
}

// noticeLoss puts away the tabs of a browser that has died, in case an action
// arrives before watch sees it.
func (m *Manager) noticeLoss() {
	m.mu.Lock()
	chrome := m.chrome
	m.mu.Unlock()
	if chrome != nil && chrome.ctx.Err() != nil {
		m.lost(chrome)
	}
}

// lost forgets a browser that ended by itself. Its tabs keep their ids and
// addresses, and open again when the agent next uses them.
func (m *Manager) lost(chrome *chromium) {
	m.mu.Lock()
	if m.chrome != chrome || m.closed {
		m.mu.Unlock()
		return
	}
	m.chrome = nil
	var dead []*tabEntry
	var changed []string
	for sessionID, st := range m.sessions {
		before := len(dead)
		for id, e := range st.tabs {
			if e.away == "" {
				st.tabs[id] = e.putAway(awayCrashed)
				dead = append(dead, e)
			}
		}
		if len(dead) > before {
			changed = append(changed, sessionID)
		}
	}
	m.mu.Unlock()
	slog.Warn("browser: the headless browser stopped unexpectedly", "tabs", len(dead))
	for _, sessionID := range changed {
		m.notifyTabsChanged(sessionID)
	}
	go func() {
		defer crashreport.Recover()
		for _, e := range dead {
			m.stopStream(e)
			m.abCloseSession(context.Background(), e)
			e.cancel()
		}
		chrome.release()
	}()
}

// saveCookies returns the cookies that end with the browser. Chromium keeps
// the others in its profile.
func saveCookies(chrome *chromium) ([]*network.CookieParam, error) {
	ctx, cancel := context.WithTimeout(chrome.ctx, cookieTimeout)
	defer cancel()
	res, err := cdp.Call(ctx, chromedp.FromContext(chrome.ctx).Browser, storage.GetCookies, storage.GetCookiesParams{})
	if err != nil {
		return nil, err
	}
	var saved []*network.CookieParam
	for _, c := range res.Cookies {
		if !c.Session || c.PartitionKeyOpaque {
			continue
		}
		p := &network.CookieParam{
			Name: c.Name, Value: c.Value, Domain: c.Domain, Path: c.Path,
			Secure: c.Secure, HTTPOnly: c.HTTPOnly, SameSite: c.SameSite, Priority: c.Priority,
			SourceScheme: c.SourceScheme, SourcePort: c.SourcePort, PartitionKey: c.PartitionKey,
		}
		// Naming a domain would share a cookie with every subdomain; one
		// without the leading dot belongs to its own host only.
		if c.Domain != "" && c.Domain[0] != '.' {
			scheme := "http"
			if c.Secure || c.SourceScheme == network.CookieSourceSchemeSecure {
				scheme = "https"
			}
			p.URL, p.Domain = scheme+"://"+c.Domain+"/", ""
		}
		saved = append(saved, p)
	}
	return saved, nil
}

func restoreCookies(chrome *chromium, saved []*network.CookieParam) {
	ctx, cancel := context.WithTimeout(chrome.ctx, cookieTimeout)
	defer cancel()
	set := func(cookies ...*network.CookieParam) error {
		_, err := cdp.Call(ctx, chromedp.FromContext(chrome.ctx).Browser, storage.SetCookies, storage.SetCookiesParams{Cookies: cookies})
		return err
	}
	if set(saved...) == nil {
		return
	}
	// One refused cookie fails the whole batch.
	refused := 0
	for _, c := range saved {
		if set(c) != nil {
			refused++
		}
	}
	if refused > 0 {
		slog.Warn("browser: some sign-ins could not be restored", "cookies", refused)
	}
}
