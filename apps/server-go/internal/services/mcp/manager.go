// Manager owns the live MCP connections: one lazily-established session per
// enabled server, with status tracking, tool caching, reconnect-on-demand and
// a stop for local servers nobody is using.
package mcp

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"maps"
	"net/url"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/MoeForge/moego/json"
	"github.com/MoeForge/moego/regexp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	sdk "github.com/modelcontextprotocol/go-sdk/mcp"
)

const (
	StatusDisconnected = "disconnected"
	StatusConnecting   = "connecting"
	StatusNeedsAuth    = "needs_auth" // browser sign-in in progress
	StatusConnected    = "connected"
	StatusError        = "error"

	connectTimeout = 30 * time.Second
	// defaultIdleTimeout is how long an unused local server keeps running.
	defaultIdleTimeout = 15 * time.Minute
	// viewIdleFactor stretches it for a server that has drawn an MCP App
	// view: the server is not told when the view closes, and a click in one
	// left open should still find the state it was drawn from.
	viewIdleFactor = 4
	// stopTimeout covers the longest a session takes to stop.
	stopTimeout = 10 * time.Second
	// closeAllTimeout stays under the 15s `console stop` allows before SIGKILL.
	closeAllTimeout = 8 * time.Second
)

var errNeedsSignIn = errors.New("sign-in is needed; connect it in Settings → MCP")

// ServerStatus is the API-facing snapshot of one server: the stored config
// plus its live state.
//
// The whole config is embedded rather than copied field by field because the
// desktop edit form is populated from these list entries. A summary would
// round-trip a server without its url, env or auth and silently drop them on
// the next save.
type ServerStatus struct {
	ServerConfig
	Status string `json:"status"`
	Error  string `json:"error,omitempty"`
	// AuthURL is set while browser sign-in is pending so the UI can offer
	// it if the automatic browser open failed.
	AuthURL string `json:"authUrl,omitempty"`
	// Tools is shared with the live connection: read it, never change it.
	Tools []RemoteTool `json:"tools,omitempty"`
}

type serverState struct {
	id      string
	status  string
	err     string
	authURL string
	client  *Client
	// tools is replaced as a whole, never edited, so readers may share it. It
	// outlives an idle stop, which lets a chat restore its tools without
	// starting the server again.
	tools []RemoteTool
	// views caches MCP App views by ui:// uri for this connection.
	views     map[string]*UIResource
	viewBytes int
	cancel    context.CancelFunc
	// redirectURL carries the client-supplied OAuth callback origin for
	// this connect attempt; empty means the server-owned loopback.
	redirectURL string
	// ready is closed when the current connect attempt finishes.
	ready chan struct{}
	// signIn is closed when the attempt starts waiting for the user's browser.
	signIn chan struct{}
	// stopped is closed once the session and its process are gone.
	stopped chan struct{}
	// retired marks a state Disconnect or a newer Connect has dropped. A
	// connect that finishes afterwards must close what it opened.
	retired bool

	// local servers run as a child process, so only they are stopped when idle.
	local     bool
	inUse     int
	lastUsed  time.Time
	drewView  bool
	idleTimer *time.Timer
}

type Manager struct {
	Config      *ConfigStore
	Credentials *CredentialStore
	OAuth       *OAuthCoordinator
	// IdleTimeout is how long an unused local server keeps running.
	IdleTimeout time.Duration

	mu     sync.Mutex
	states map[string]*serverState
	// closing holds the stopped channel of a session still shutting down, so
	// a reconnect never runs two copies of one server at once.
	closing map[string]chan struct{}
}

func NewManager(cfg *ConfigStore, creds *CredentialStore, oauth *OAuthCoordinator) *Manager {
	if oauth == nil {
		oauth = NewOAuthCoordinator()
	}
	return &Manager{
		Config: cfg, Credentials: creds, OAuth: oauth, IdleTimeout: defaultIdleTimeout,
		states: map[string]*serverState{}, closing: map[string]chan struct{}{},
	}
}

// Connect starts connecting in the background and returns immediately.
// Progress is visible through Status; Ensure waits for the outcome.
func (m *Manager) Connect(id string, redirectURL ...string) error {
	var redirect string
	if len(redirectURL) > 0 {
		redirect = redirectURL[0]
	}
	_, err := m.connect(id, redirect)
	return err
}

// connect returns the live or pending state of a server, starting an attempt
// when there is none.
func (m *Manager) connect(id, redirect string) (*serverState, error) {
	cfg, ok, err := m.Config.Get(id)
	if err != nil {
		return nil, err
	}
	if !ok {
		return nil, fmt.Errorf("mcp server %q not found", id)
	}
	if !cfg.Enabled {
		return nil, fmt.Errorf("mcp server %q is disabled", id)
	}
	m.mu.Lock()
	if st := m.states[id]; st != nil && (st.status == StatusConnecting || st.status == StatusNeedsAuth || st.status == StatusConnected) {
		if redirect == "" || redirect == st.redirectURL {
			// Same flow: no-op. A client retry with a NEW loopback URI must
			// replace the pending attempt though — otherwise the old attempt
			// keeps its stale callback port and the browser redirects to a
			// listener that is no longer running.
			m.mu.Unlock()
			return st, nil
		}
		slog.Info("mcp connect: retry replaces pending flow", "server", id, "oldRedirect", st.redirectURL, "newRedirect", redirect)
		m.retire(st)
	}
	ctx, cancel := context.WithCancel(context.Background())
	st := &serverState{
		id: id, status: StatusConnecting, cancel: cancel, redirectURL: redirect,
		ready: make(chan struct{}), signIn: make(chan struct{}), stopped: make(chan struct{}),
		local: cfg.Transport == TransportStdio,
	}
	previous := m.closing[id]
	m.states[id] = st
	m.mu.Unlock()
	publishState(id)
	go func() {
		defer crashreport.Recover()
		m.run(ctx, cfg, st, previous)
	}()
	return st, nil
}

// retire drops st and stops its session in the background; closing[st.id]
// reports when it is gone. m.mu must be held.
func (m *Manager) retire(st *serverState) {
	st.retired = true
	delete(m.states, st.id)
	st.cancel()
	m.stopSession(st)
}

// stopSession closes st's client in the background. m.mu must be held.
func (m *Manager) stopSession(st *serverState) {
	if st.idleTimer != nil {
		st.idleTimer.Stop()
	}
	select {
	case <-st.stopped:
		return
	default:
	}
	m.closing[st.id] = st.stopped
	client := st.client
	st.client = nil
	st.dropViews()
	if client == nil {
		return // still connecting: run sees retired and cleans up
	}
	go func() {
		defer crashreport.Recover()
		_ = client.Close()
	}()
}

// sessionGone records that st's session and process have ended.
func (m *Manager) sessionGone(st *serverState) {
	close(st.stopped)
	m.mu.Lock()
	if m.closing[st.id] == st.stopped {
		delete(m.closing, st.id)
	}
	m.mu.Unlock()
}

func (s *serverState) dropViews() { s.views, s.viewBytes = nil, 0 }

// AutoConnect connects, in the background, every enabled server that already
// has a saved credential, so Status reflects reality after a restart. Servers
// with no stored token (first login still needed) are left disconnected so no
// browser is opened unprompted. Returns the ids it started.
func (m *Manager) AutoConnect() []string {
	cfgs, err := m.Config.List()
	if err != nil {
		slog.Warn("mcp autoconnect: list servers", "error", err)
		return nil
	}
	var started []string
	for _, c := range cfgs {
		if !c.Enabled || c.Auth == nil || c.Auth.Type == AuthNone || c.Auth.TokenRef == "" || !m.hasCredential(c) {
			continue
		}
		if err := m.Connect(c.ID); err != nil {
			slog.Warn("mcp autoconnect failed", "id", c.ID, "error", err)
			continue
		}
		started = append(started, c.ID)
	}
	return started
}

// hasCredential reports whether a server that needs a sign-in already has one
// stored. Servers without auth always pass.
func (m *Manager) hasCredential(c ServerConfig) bool {
	if c.Auth == nil || c.Auth.Type == AuthNone {
		return true
	}
	cred, ok, err := m.Credentials.Get(c.Auth.TokenRef)
	if err != nil || !ok {
		return false
	}
	return c.Auth.Type != AuthOAuth2 || cred.AccessToken != "" || cred.RefreshToken != ""
}

func (m *Manager) update(st *serverState, fn func(*serverState)) {
	m.mu.Lock()
	fn(st)
	m.mu.Unlock()
	publishState(st.id)
}

// publishState reports that a server's row changed, so a client waiting for
// a connection or a sign-in URL refetches the list instead of polling it.
func publishState(id string) {
	events.Publish(events.EntityMcpServer, id, events.OpUpdated, "")
}

// fail ends a connect attempt that opened nothing, or has closed it again.
func (m *Manager) fail(st *serverState, err error) {
	m.mu.Lock()
	retired := st.retired
	st.status, st.err, st.authURL = StatusError, err.Error(), ""
	m.mu.Unlock()
	if !retired {
		slog.Warn("mcp connect failed", "error", err)
		publishState(st.id)
	}
	close(st.ready)
	m.sessionGone(st)
}

func (m *Manager) run(ctx context.Context, cfg ServerConfig, st *serverState, previous <-chan struct{}) {
	if previous != nil {
		select {
		case <-previous:
		case <-time.After(stopTimeout):
			slog.Warn("mcp server did not stop before its reconnect", "server", cfg.ID)
		}
	}
	if err := ctx.Err(); err != nil {
		m.fail(st, err)
		return
	}
	timeout := connectTimeout
	usesOAuth := cfg.Transport == TransportHTTP && cfg.Auth != nil && cfg.Auth.Type == AuthOAuth2
	if usesOAuth {
		timeout = authTimeout + connectTimeout
	}
	cctx, ccancel := context.WithTimeout(ctx, timeout)
	defer ccancel()

	var transport sdk.Transport
	var err error
	if usesOAuth {
		h, herr := m.OAuth.NewHandler(cfg, m.Credentials, func(u string) {
			m.update(st, func(s *serverState) {
				if s.status == StatusConnecting {
					close(s.signIn)
				}
				s.status, s.authURL = StatusNeedsAuth, u
			})
		}, st.redirectURL)
		if herr != nil {
			m.fail(st, herr)
			return
		}
		transport, err = buildTransport(cfg, m.Credentials, h)
	} else {
		transport, err = buildTransport(cfg, m.Credentials, nil)
	}
	if err != nil {
		m.fail(st, err)
		return
	}

	sdkClient := newSDKClient(func() {
		go func() {
			defer crashreport.Recover()
			m.refreshTools(cfg.ID, st)
		}()
	})
	session, err := sdkClient.Connect(cctx, transport, nil)
	if err != nil {
		m.fail(st, fmt.Errorf("connect: %w", err))
		return
	}
	client := &Client{session: session}
	tools, err := client.ListTools(cctx, true)
	if err != nil {
		_ = client.Close()
		m.fail(st, fmt.Errorf("list tools: %w", err))
		return
	}
	m.mu.Lock()
	if st.retired {
		m.mu.Unlock()
		_ = client.Close()
		m.fail(st, errors.New("disconnected"))
		return
	}
	st.status, st.err, st.authURL, st.client, st.tools = StatusConnected, "", "", client, tools
	m.touch(st)
	m.mu.Unlock()
	publishState(st.id)
	close(st.ready)

	// Session ended (server exited / network dropped): mark disconnected so
	// the next Ensure reconnects.
	go func() {
		defer crashreport.Recover()
		_ = client.Wait()
		m.mu.Lock()
		dropped := st.client == client
		if dropped {
			st.status, st.client, st.tools = StatusDisconnected, nil, nil
			st.dropViews()
			m.closing[st.id] = st.stopped
		}
		m.mu.Unlock()
		if dropped {
			publishState(st.id)
		}
		// Waits for the child process, which can outlive the connection.
		_ = client.Close()
		m.sessionGone(st)
	}()
}

// touch restarts st's idle countdown. m.mu must be held.
func (m *Manager) touch(st *serverState) {
	st.lastUsed = time.Now()
	if !st.local || st.client == nil || m.IdleTimeout <= 0 {
		return
	}
	if st.idleTimer == nil {
		st.idleTimer = time.AfterFunc(m.idleWindow(st), func() {
			defer crashreport.Recover()
			m.stopIfIdle(st)
		})
		return
	}
	st.idleTimer.Reset(m.idleWindow(st))
}

func (m *Manager) idleWindow(st *serverState) time.Duration {
	if st.drewView {
		return viewIdleFactor * m.IdleTimeout
	}
	return m.IdleTimeout
}

// stopIfIdle stops a local server nobody has used for its idle window. The
// next Ensure starts it again.
func (m *Manager) stopIfIdle(st *serverState) {
	cfg, ok, err := m.Config.Get(st.id)
	m.mu.Lock()
	// A call in progress restarts the countdown when it ends.
	if st.client == nil || st.inUse > 0 {
		m.mu.Unlock()
		return
	}
	left := m.idleWindow(st) - time.Since(st.lastUsed)
	if err != nil || (ok && cfg.KeepAlive) {
		left = m.idleWindow(st)
	}
	if left > 0 {
		st.idleTimer.Reset(left)
		m.mu.Unlock()
		return
	}
	st.status = StatusDisconnected
	m.stopSession(st)
	m.mu.Unlock()
	slog.Info("mcp server stopped after sitting idle", "server", st.id)
	publishState(st.id)
}

func (m *Manager) refreshTools(id string, st *serverState) {
	m.mu.Lock()
	client := st.client
	m.mu.Unlock()
	if client == nil {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), connectTimeout)
	defer cancel()
	tools, err := client.ListTools(ctx, false)
	if err != nil {
		slog.Warn("mcp refresh tools failed", "server", id, "error", err)
		return
	}
	// A changed tool list can come with changed views, so they are refetched.
	m.update(st, func(s *serverState) {
		if s.client == client {
			s.tools = tools
			s.dropViews()
		}
	})
}

// Ensure connects if needed and blocks until the server is usable, the
// attempt fails, or ctx ends.
func (m *Manager) Ensure(ctx context.Context, id string) error {
	_, _, release, err := m.use(ctx, id)
	if err != nil {
		return err
	}
	release()
	return nil
}

// use returns the connected client, connecting first when needed. The server
// is not stopped for idling until release is called.
func (m *Manager) use(ctx context.Context, id string) (st *serverState, client *Client, release func(), err error) {
	// The session can drop between ready and the check: retry once.
	for attempt := 0; attempt < 2; attempt++ {
		st, err := m.connect(id, "")
		if err != nil {
			return nil, nil, nil, err
		}
		select {
		case <-st.ready:
		case <-ctx.Done():
			return nil, nil, nil, ctx.Err()
		}
		m.mu.Lock()
		if client := st.client; client != nil && st.status == StatusConnected {
			st.inUse++
			m.mu.Unlock()
			return st, client, func() {
				m.mu.Lock()
				st.inUse--
				m.touch(st)
				m.mu.Unlock()
			}, nil
		}
		status, msg := st.status, st.err
		m.mu.Unlock()
		if status == StatusError {
			return nil, nil, nil, fmt.Errorf("%s", msg)
		}
	}
	return nil, nil, nil, fmt.Errorf("mcp server %q is not connected", id)
}

// useForView is use on behalf of an MCP App view.
func (m *Manager) useForView(ctx context.Context, id string) (*serverState, *Client, func(), error) {
	st, client, release, err := m.use(ctx, id)
	if err == nil {
		m.mu.Lock()
		st.drewView = true
		m.mu.Unlock()
	}
	return st, client, release, err
}

// EnsureSignedIn is Ensure for a server whose user is not at hand: it fails when
// someone would have to sign in.
func (m *Manager) EnsureSignedIn(ctx context.Context, cfg ServerConfig) error {
	return m.ensureSignedIn(ctx, cfg)
}

// Redact removes the stored sign-ins of MCP servers from text, also where text
// is JSON.
func (m *Manager) Redact(text string) string {
	for _, secret := range m.secrets() {
		text = strings.ReplaceAll(text, secret, "[redacted]")
		if quoted, err := json.Marshal(secret); err == nil {
			text = strings.ReplaceAll(text, string(quoted[1:len(quoted)-1]), "[redacted]")
		}
	}
	return text
}

// secretName matches settings that hold a secret by the look of their name.
var secretName = regexp.MustCompile(`(?i)token|key|secret|passw|auth|credential`)

func (m *Manager) secrets() []string {
	var out []string
	add := func(values ...string) {
		for _, v := range values {
			// Short values would blank out ordinary text.
			if len(v) >= 8 {
				out = append(out, v)
			}
		}
	}
	for _, c := range m.Credentials.all() {
		add(c.Header, c.AccessToken, c.RefreshToken, c.ClientSecret)
		if _, value, ok := strings.Cut(c.Header, " "); ok {
			add(value)
		}
	}
	if m.Config == nil {
		return out
	}
	configs, err := m.Config.List()
	if err != nil {
		return out
	}
	for _, cfg := range configs {
		for name, value := range cfg.Env {
			if secretName.MatchString(name) {
				add(value)
			}
		}
		if u, err := url.Parse(cfg.URL); err == nil {
			for _, values := range u.Query() {
				add(values...)
			}
			if password, ok := u.User.Password(); ok {
				add(password)
			}
		}
	}
	return out
}

// ensureSignedIn is Ensure for callers with no user at hand: it returns
// errNeedsSignIn instead of waiting for someone to finish in the browser.
func (m *Manager) ensureSignedIn(ctx context.Context, cfg ServerConfig) error {
	if !m.hasCredential(cfg) {
		return errNeedsSignIn
	}
	st, err := m.connect(cfg.ID, "")
	if err != nil {
		return err
	}
	select {
	case <-st.ready:
		return m.Ensure(ctx, cfg.ID)
	case <-st.signIn:
		return errNeedsSignIn
	case <-ctx.Done():
		return ctx.Err()
	}
}

// Tools returns the tools a server last listed; an idle-stopped server keeps
// them. The slice is shared: read it, never change it.
func (m *Manager) Tools(id string) []RemoteTool {
	m.mu.Lock()
	defer m.mu.Unlock()
	if st := m.states[id]; st != nil {
		return st.tools
	}
	return nil
}

// Tool looks up one tool of a server by its own name.
func (m *Manager) Tool(id, name string) (RemoteTool, bool) {
	list := m.Tools(id)
	if i := slices.IndexFunc(list, func(t RemoteTool) bool { return t.Name == name }); i >= 0 {
		return list[i], true
	}
	return RemoteTool{}, false
}

// Call runs a tool, reconnecting first when the session dropped.
func (m *Manager) Call(ctx context.Context, id, tool string, args map[string]any) (*sdk.CallToolResult, error) {
	_, client, release, err := m.use(ctx, id)
	if err != nil {
		return nil, err
	}
	defer release()
	return client.Call(ctx, tool, args)
}

// Disconnect drops the session and cancels any pending sign-in. The process
// may take a few seconds to exit; that happens in the background.
func (m *Manager) Disconnect(id string) {
	m.mu.Lock()
	st := m.states[id]
	if st == nil {
		m.mu.Unlock()
		return
	}
	m.retire(st)
	m.mu.Unlock()
	publishState(id)
}

// Update saves changed settings of a server. A session they no longer fit is
// dropped, so the next use connects with the new ones; a change to the label
// or permissions alone leaves it running.
func (m *Manager) Update(prev, next ServerConfig) (ServerConfig, error) {
	saved, err := m.Config.Save(next)
	if err != nil {
		return ServerConfig{}, err
	}
	if !saved.Enabled || !saved.sameConnection(prev) {
		m.Disconnect(saved.ID)
	}
	return saved, nil
}

// ResetAuth drops the stored credential so the next connect signs in afresh.
func (m *Manager) ResetAuth(id string) error {
	cfg, ok, err := m.Config.Get(id)
	if err != nil {
		return err
	}
	if !ok {
		return fmt.Errorf("mcp server %q not found", id)
	}
	m.Disconnect(id)
	if cfg.Auth != nil && cfg.Auth.TokenRef != "" {
		_, err = m.Credentials.Delete(cfg.Auth.TokenRef)
	}
	return err
}

// Status lists every configured server with its live state.
func (m *Manager) Status() ([]ServerStatus, error) {
	cfgs, err := m.Config.List()
	if err != nil {
		return nil, err
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	out := make([]ServerStatus, 0, len(cfgs))
	for _, c := range cfgs {
		out = append(out, m.statusLocked(c))
	}
	return out, nil
}

// StatusOf is Status for one server; ok is false when it doesn't exist.
func (m *Manager) StatusOf(id string) (st ServerStatus, ok bool, err error) {
	cfg, ok, err := m.Config.Get(id)
	if err != nil || !ok {
		return ServerStatus{}, false, err
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.statusLocked(cfg), true, nil
}

func (m *Manager) statusLocked(c ServerConfig) ServerStatus {
	s := ServerStatus{ServerConfig: c, Status: StatusDisconnected}
	if st := m.states[c.ID]; st != nil {
		s.Status, s.Error, s.AuthURL, s.Tools = st.status, st.err, st.authURL, st.tools
	}
	return s
}

// CloseAll ends every session at once, waits for their processes to exit, and
// stops the OAuth listener (server shutdown).
func (m *Manager) CloseAll() {
	m.mu.Lock()
	for _, st := range m.states {
		m.retire(st)
	}
	waiting := slices.Collect(maps.Values(m.closing))
	m.mu.Unlock()
	timeout := time.After(closeAllTimeout)
	for _, stopped := range waiting {
		select {
		case <-stopped:
		case <-timeout:
			slog.Warn("mcp servers still running at shutdown")
			m.OAuth.Close()
			return
		}
	}
	m.OAuth.Close()
}
