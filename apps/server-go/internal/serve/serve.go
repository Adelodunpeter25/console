// Package serve runs the agent server (Fiber API with graceful shutdown).
// It backs both cmd/server and the CONSOLE_SERVE=1 mode of the multi-call
// console binary.
package serve

import (
	"context"
	notification "github.com/Adelodunpeter25/console/apps/server-go/internal/services/notification"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/promptsync"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/push"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/skillsync"
	"log/slog"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	_ "net/http/pprof"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/auth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/commands"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/gitconfig"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/antigravity"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/claude"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/codex"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/routes"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browser"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/egress"
	fssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/usagestats"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/tunnel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/tunnel/opentunnel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// logLevelFromEnv honours LOG_LEVEL (debug|info|warn|error) so a debugging
// session does not need a rebuild. An unset or unrecognised value keeps info.
func logLevelFromEnv() slog.Level {
	switch strings.ToLower(strings.TrimSpace(os.Getenv("LOG_LEVEL"))) {
	case "debug":
		return slog.LevelDebug
	case "warn", "warning":
		return slog.LevelWarn
	case "error":
		return slog.LevelError
	default:
		return slog.LevelInfo
	}
}

// retentionSweepInterval is how often the server repeats chat retention and
// daemon log cleanup while it is alive.
const retentionSweepInterval = time.Hour

// startDeletedChatSweep settles chats whose time for it is up, soft-deletes chats
// settled past retention and purges
// soft-deleted chats past retention, once immediately, then hourly. It returns
// a stop func for shutdown.
func startDeletedChatSweep(runs *run.Service) func() {
	sweep := func() {
		if settled := runs.SettleOverdueSessions(); len(settled) > 0 {
			slog.Info("settled chats after the time they were given", "count", len(settled))
		}
		if deleted := runs.DeleteExpiredSettledSessions(); len(deleted) > 0 {
			slog.Info("deleted chats settled for more than 7 days", "count", len(deleted))
		}
		purged := runs.PurgeExpiredDeletedSessions()
		if len(purged) > 0 {
			slog.Info("purged deleted chats older than 7 days", "count", len(purged))
		}
	}
	ticker := time.NewTicker(retentionSweepInterval)
	done := make(chan struct{})
	go func() {
		defer crashreport.Recover()
		// The first sweep runs here, not before the listener: a backlog of
		// expired chats costs about 0.3ms each and would hold up boot.
		sweep()
		for {
			select {
			case <-ticker.C:
				sweep()
			case <-done:
				return
			}
		}
	}()
	return func() {
		ticker.Stop()
		close(done)
	}
}

// startLogPrune expires rotated daemon logs once immediately, then hourly.
// It returns a stop func for shutdown; cleanup never fails server startup.
func startLogPrune() func() {
	prune := func() { daemon.PruneOldLogs(time.Now()) }
	prune()
	ticker := time.NewTicker(retentionSweepInterval)
	done := make(chan struct{})
	go func() {
		defer crashreport.Recover()
		for {
			select {
			case <-ticker.C:
				prune()
			case <-done:
				return
			}
		}
	}()
	return func() {
		ticker.Stop()
		close(done)
	}
}

// startUsagePrune drops usage rows older than the stats API can return, so
// the table does not keep every token count ever recorded.
func startUsagePrune(manager *db.DB) func() {
	stats := usagestats.NewService(manager)
	prune := func() {
		before := time.Now().AddDate(0, 0, -400).UnixMilli()
		if n, err := stats.PurgeBefore(before); err != nil {
			slog.Warn("usage prune failed", "error", err)
		} else if n > 0 {
			slog.Info("pruned old usage runs", "count", n)
		}
	}
	prune()
	ticker := time.NewTicker(retentionSweepInterval)
	done := make(chan struct{})
	go func() {
		defer crashreport.Recover()
		for {
			select {
			case <-ticker.C:
				prune()
			case <-done:
				return
			}
		}
	}()
	return func() {
		ticker.Stop()
		close(done)
	}
}

// startGrantPurge deletes spent pairing grants on a timer, and returns a
// stop func for shutdown.
//
// Pairing grants are one-time: once redeemed (or expired) they can never
// be used, so keeping them only grows the table.
func startGrantPurge(database *db.DB) func() {
	ticker := time.NewTicker(time.Hour)
	done := make(chan struct{})
	go func() {
		defer crashreport.Recover()
		for {
			select {
			case <-ticker.C:
				database.PurgePairingGrants(time.Now().UnixMilli())
			case <-done:
				return
			}
		}
	}()
	return func() {
		ticker.Stop()
		close(done)
	}
}

// Run starts the server and blocks until SIGINT/SIGTERM. It returns nil on
// clean shutdown and a non-nil error when startup fails.
func Run() error {
	// Before anything else, so a panic during startup is reported too.
	stopCrashReporting := crashreport.Start()
	defer stopCrashReporting()

	// A server started from a terminal (make dev-server) writes its logs to
	// that terminal. When the terminal goes away while the server is still
	// running, the next write hits EPIPE, which Go's runtime turns into a
	// fatal SIGPIPE. Keep the process alive instead: losing the log pipe is
	// not a reason to take the daemon down.
	sysproc.IgnoreBrokenPipe()

	logger := slog.New(slog.NewJSONHandler(os.Stdout, &slog.HandlerOptions{
		Level: logLevelFromEnv(),
	}))
	slog.SetDefault(logger)

	// Read once and removed: everything the server spawns inherits its env.
	var crashedAt time.Time
	if ms, err := strconv.ParseInt(os.Getenv(utils.CrashedAtEnv), 10, 64); err == nil {
		crashedAt = time.UnixMilli(ms)
		slog.Warn("restarted after a crash", "crashed_at", crashedAt)
	}
	_ = os.Unsetenv(utils.CrashedAtEnv)

	// The per-machine env file holds provider keys and harness flags.
	// `console start` merges it into the daemon environment, but a server
	// started any other way (go run ./cmd/server, make dev-server) would
	// miss it. Load it here so the file means the same thing on every start
	// path. A variable already set in the environment wins — the file fills
	// gaps, it never overrides an explicit setting. Before the first
	// terminal spawn, because PtyManager caches os.Environ() in a
	// sync.Once and would miss anything set later.
	utils.ApplyEnvFile()

	// Repair a stale daemon PATH (e.g. launched before mise/nvm was
	// activated) from the user's login-interactive shell, PATH only. Every
	// spawn path derives env from os.Environ(), so this one Setenv fixes
	// agent bash, background jobs, project scripts, and the PTY base env
	// alike. Before the first terminal spawn and before gitconfig below,
	// for the same PtyManager-cache reason as ApplyEnvFile. Best-effort:
	// any harvest failure keeps the inherited PATH.
	utils.ResolveLoginPath()

	// Teach git about the GitHub credential helper before anything can spawn:
	// PtyManager caches os.Environ() in a sync.Once on first use, so a
	// Setenv after the first terminal spawn would silently miss every shell.
	// Best-effort — a server without git auth is still perfectly usable, so a
	// failure here is logged rather than fatal.
	if err := gitconfig.Configure(); err != nil {
		slog.Warn("git credential helper not configured", "error", err)
	}

	manager, err := db.Open(db.OpenOptions{})
	if err != nil {
		slog.Error("failed to open database", "error", err)
		return err
	}
	defer manager.Close()

	// Renders were replaced by artifacts with no legacy support; remove the
	// folders the old tool left behind.
	utils.SweepLegacySessionRenders(manager.StorageDir())

	watch, err := fssvc.NewFsWatchService()
	if err != nil {
		slog.Error("failed to start fs watcher", "error", err)
		return err
	}
	defer watch.Close()

	ports := terminal.NewPortRegistry()
	defer ports.CloseAll()
	port, err := strconv.Atoi(os.Getenv("PORT"))
	if err != nil {
		port = 3000
	}
	ports.Reserve(port)
	ports.LoadDismissed(filepath.Join(utils.ConsoleStorageDir(), "removed-ports.json"))
	ports.StartReaper(5 * time.Second)
	notifications := notification.NewService()

	// Plain HTTP serves the API. Encrypted remote access is provided by the
	// OpenTunnel/relay TLS reverse proxy below, not by this listener.
	tokenIssuer, err := auth.NewTokenIssuerStrict()
	if err != nil {
		slog.Error("failed to initialize authentication", "error", err)
		return err
	}
	identity, err := auth.LoadServerIdentity()
	if err != nil {
		slog.Error("failed to load server identity", "error", err)
		return err
	}
	// With the port, because two servers can share one storage folder.
	ports.SetServer(identity.ID + ":" + strconv.Itoa(port))
	authManager := auth.NewManager(manager, tokenIssuer)
	authManager.Identity = identity
	// No pairing grant is minted here, and none is printed. A grant is a
	// credential, and the daemon's output is a log file — a place credentials
	// leak from. `console pair` prints one on the terminal instead.
	//
	// Spent grants are purged here instead: the table would otherwise grow
	// without bound, one row per pairing attempt.
	manager.PurgePairingGrants(time.Now().UnixMilli())
	tunnelDir := filepath.Join(utils.ConsoleStorageDir(), "tunnel")
	account := &cloudauth.Service{Dir: utils.ConsoleStorageDir(), Info: func() cloudauth.Info {
		info := cloudauth.Info{Name: identity.Name}
		if remote, ok := tunnel.ReadInfo(tunnelDir); ok {
			info.NodeID, info.PublicURL = remote.NodeID, remote.URL
		}
		if info.PublicURL == "" {
			info.PublicURL = browserURL(tunnelDir)
		}
		if settings, err := egress.LoadSettings(utils.ConsoleStorageDir()); err == nil {
			info.ShareInternet = settings.Share
		}
		if remote.Enabled() {
			if settings, err := remote.LoadSettings(utils.ConsoleStorageDir()); err == nil {
				info.RemoteWork = settings.Allow
			}
		}
		return info
	}}
	accountService = account
	egressService = &egress.Service{Dir: utils.ConsoleStorageDir(), Peers: account.Peers, Refresh: account.Sync, OnListen: ports.Reserve}
	account.OnPeers = func(peers []cloudauth.Peer) {
		if err := egress.SavePeers(utils.ConsoleStorageDir(), peers); err != nil {
			slog.Warn("could not save the peer list", "error", err)
		}
		remoteService.Enforce()
	}
	remoteService = newRemoteService(manager, account)
	home, _ := os.UserHomeDir()
	skillSync := &skillsync.Service{Account: account, Home: home, StateDir: utils.ConsoleStorageDir()}
	account.OnSkills = skillSync.Notify
	skillSync.Start()
	defer skillSync.Close()
	promptSync := &promptsync.Service{Account: account, DB: manager}
	account.OnPrompts = promptSync.Notify
	promptSync.Start()
	defer promptSync.Close()
	account.Start()
	defer account.Close()
	pushes := push.NewService(utils.ConsoleStorageDir(), account)
	notifications.OnPush = pushes.Handle
	app, runs, shutdownAll := routes.New(routes.Config{
		DB: manager, Watch: watch, Ports: ports, Notifications: notifications,
		TokenIssuer: tokenIssuer, Identity: identity,
		Account: account, StorageDir: utils.ConsoleStorageDir(),
		Egress: egressService, Remote: remoteService, CrashedAt: crashedAt,
	})
	runs.BrowserManager().Proxy = egressService.ProxyURL
	runs.SetCloud(account)
	remoteService.Start()
	go browser.CleanLeftovers()
	egressService.Start()
	// Keeps the server on the latest release, restarting only while idle.
	// Its routes must exist before the listener starts.
	updater := commands.StartAutoUpdate(commands.AutoUpdateOptions{
		Busy:     func() bool { return runs.Busy() || remoteService.Busy() },
		Announce: func(commit string) { notifications.Push(run.ServerUpdatingNotification(commit)) },
	})
	routes.RegisterUpdateRoutes(app, updater.Status, updater.Update)
	routes.RegisterPushRoutes(app, pushes)
	sessionSvc := services.NewSessionService(manager)

	// Chats settled for 7 days are soft-deleted; deleted chats stay
	// restorable for 7 days, then the backend purges them permanently. The
	// sweep runs once at startup plus once an hour.
	stopSweep := startDeletedChatSweep(runs)
	defer stopSweep()

	// Servers often outlive the daemon's startup-only log roll, so expired
	// rotated logs are pruned on the same hourly schedule.
	stopLogPrune := startLogPrune()
	defer stopLogPrune()

	// Spent pairing grants are purged hourly as well as at startup: a
	// server that hands out a URL every few minutes would otherwise
	// accumulate a row per attempt.
	stopGrantPurge := startGrantPurge(manager)
	defer stopGrantPurge()

	stopUsagePrune := startUsagePrune(manager)
	defer stopUsagePrune()

	// Warm the Antigravity model cache in the background when logged in, so
	// the provider catalog serves discovered models (with context windows)
	// from the first client read instead of an empty list. Best-effort:
	// boot never waits on it and failures just leave the cache cold.
	if antigravity.CredentialExists() {
		go func() {
			defer crashreport.Recover()
			ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
			defer cancel()
			antigravity.CachedModels(ctx)
		}()
	}
	if claude.CredentialExists() {
		go func() {
			defer crashreport.Recover()
			ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
			defer cancel()
			claude.CachedModels(ctx)
		}()
	}
	if codex.CredentialExists() {
		go func() {
			defer crashreport.Recover()
			ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
			defer cancel()
			codex.CachedModels(ctx)
		}()
	}

	addr := ":3000"
	if p := os.Getenv("PORT"); p != "" {
		addr = ":" + p
	}

	go func() {
		defer crashreport.Recover()
		slog.Info("server listening", "addr", addr)
		if err := app.Listen(addr); err != nil {
			slog.Error("server stopped", "error", err)
			os.Exit(1)
		}
	}()

	routes.RegisterDebugRoutes(app, notifications, sessionSvc)
	startDebugPprof()

	// Remote access: a permanent public HTTPS address through OpenTunnel,
	// created on the first start and resumed on every later one. A tunnel that
	// cannot be reached never stops the server; it keeps retrying.
	stopTunnel := startRemoteAccess(addr, ports)
	defer stopTunnel()

	defer updater.Stop()

	quit := make(chan os.Signal, 1)
	sysproc.NotifySignals(quit)
	<-quit
	slog.Info("shutting down")
	stopTunnel()
	remoteService.Close()
	// SSE streams never go idle on their own, and fasthttp's graceful
	// shutdown waits for exactly that. Ending them first turns a shutdown
	// that would sit out the full timeout into an immediate one.
	routes.CloseStreams()
	// Before the slower cleanup: a supervisor that gives up waiting and kills
	// this process would leave the browser running and holding its profile.
	runs.BrowserManager().Close()
	// The HTTP listener drains first, then everything the server owns stops.
	_ = app.ShutdownWithTimeout(2 * time.Second)
	// Stop the server means stop everything it owns: in-flight agent runs,
	// detached background bash jobs, terminal PTYs, and managed project
	// scripts — not just the HTTP listener.
	shutdownAll()
	return nil
}

// remoteAccessDisabled reports whether the operator turned the tunnel off.
func remoteAccessDisabled() bool {
	switch strings.ToLower(strings.TrimSpace(os.Getenv("CONSOLE_REMOTE"))) {
	case "0", "off", "false", "no", "disabled":
		return true
	}
	return false
}

// startRemoteAccess opens the remote-access backend for this server and
// returns a function that closes it. iroh is the default; CONSOLE_RELAY=0
// (or opentunnel, off, false, no, disabled) asks for OpenTunnel, and a failed
// iroh start falls back to it. CONSOLE_REMOTE=off skips remote access;
// CONSOLE_TUNNEL_API points OpenTunnel elsewhere.
func startRemoteAccess(listenAddr string, ports *terminal.PortRegistry) func() {
	if remoteAccessDisabled() {
		slog.Info("remote access is off (CONSOLE_REMOTE)")
		if remote.Enabled() {
			slog.Warn("your other servers cannot be used either: they are reached over remote access")
		}
		return func() {}
	}
	// The tunnel forwards to this process, so aim it at the loopback port even
	// when the server binds a wildcard address.
	port := strings.TrimPrefix(listenAddr, ":")
	if _, p, err := net.SplitHostPort(listenAddr); err == nil {
		port = p
	}
	target := net.JoinHostPort("127.0.0.1", port)
	dir := filepath.Join(utils.ConsoleStorageDir(), "tunnel")
	webhooks, portLinks := webhookTunnelEnabled(), portLinksEnabled()
	if tunnel.IrohSelected() {
		peers := []tunnel.Protocol{
			{ALPN: egress.ALPN, Serve: egressService.ServeStream},
			{ALPN: remote.ALPN, Serve: remoteService.ServeStream},
		}
		stopIroh, err := tunnel.StartIroh(dir, target, peers, func(id string, open tunnel.Opener) {
			egressService.SetOpener(open.For(egress.ALPN))
			remoteService.SetOpener(open.For(remote.ALPN))
			// Record the backend before announcing readiness, so a pairing
			// process reads iroh rather than a fallback's stale address.
			_ = tunnel.SetBackend(dir, tunnel.BackendIroh)
			slog.Info("remote access ready", "iroh_node_id", id)
			// The other servers need the node ID to recognise this one.
			accountService.Refresh()
		})
		if err == nil {
			stopOpen := func() {}
			if webhooks || portLinks {
				manager, stop := startOpenTunnel(dir, target, false, !webhooks)
				stopOpen = stop
				if manager != nil && portLinks {
					stopOpen = startPortLinks(manager, ports, stop)
				}
			}
			return func() {
				stopOpen()
				stopIroh()
			}
		}
		slog.Warn("iroh unavailable, falling back to OpenTunnel", "error", err)
	}
	manager, stopOpen := startOpenTunnel(dir, target, true, false)
	if manager != nil && portLinks {
		stopOpen = startPortLinks(manager, ports, stopOpen)
	}
	return func() {
		stopOpen()
	}
}

var accountService *cloudauth.Service

var egressService *egress.Service

// remoteService refuses everything while the feature is off.
var remoteService *remote.Service

// newRemoteService builds what lets chats work on the account's other servers.
// The run service attaches the tools it runs for them.
func newRemoteService(manager *db.DB, account *cloudauth.Service) *remote.Service {
	projects := projectssvc.NewProjectService(manager)
	return &remote.Service{
		Dir: utils.ConsoleStorageDir(), Workspaces: utils.RemoteWorkspacesDir(), Projects: utils.ProjectsDir(),
		Worktrees: utils.WorktreesDir(), Peers: account.Peers, Refresh: account.Sync, Announce: account.Refresh,
		ProjectKey: func(origin, dir string) string { return projectssvc.ProjectKey(origin, utils.InstallID(), dir) },
		ListProjects: func() ([]remote.Project, error) {
			list, err := projects.List()
			out := make([]remote.Project, len(list))
			for i, p := range list {
				out[i] = remote.Project{Key: p.ProjectKey, Name: p.Name, Path: p.Path}
			}
			return out, err
		},
		AddProject: func(dir, name string) error {
			_, err := projects.Create(projectssvc.CreateProjectOptions{Name: name, Dir: dir})
			return err
		},
	}
}

func webhookTunnelEnabled() bool {
	switch strings.ToLower(strings.TrimSpace(os.Getenv("CONSOLE_WEBHOOK_TUNNEL"))) {
	case "0", "off", "false", "no", "disabled":
		return false
	}
	return true
}

// browserURL is the https address a web client can call this server at: the
// OpenTunnel hostname, once it is ready. iroh has no such address, so a server
// running it reports one only while OpenTunnel runs beside it with the server
// route on (CONSOLE_WEBHOOK_TUNNEL=off leaves it serving ports alone).
func browserURL(tunnelDir string) string {
	if tunnel.IrohSelected() && !webhookTunnelEnabled() {
		return ""
	}
	if info, ok := opentunnel.ReadInfo(tunnelDir); ok && info.Ready {
		return info.URL
	}
	return ""
}

// portLinksEnabled reports whether forwarded ports get their own OpenTunnel
// hostname. CONSOLE_PORT_TUNNEL=off gives them no public URL.
func portLinksEnabled() bool {
	switch strings.ToLower(strings.TrimSpace(os.Getenv("CONSOLE_PORT_TUNNEL"))) {
	case "0", "off", "false", "no", "disabled":
		return false
	}
	return true
}

// startPortLinks gives every forwarded port its own public hostname.
func startPortLinks(manager *opentunnel.Manager, ports *terminal.PortRegistry, stopTunnel func()) func() {
	links := &opentunnel.PortLinks{
		Manager:     manager,
		Ports:       ports.Forwarded,
		Dial:        terminal.DialLoopbackContext,
		ProbeHeader: terminal.PortLinkHeader,
		Reserve:     ports.Reserve,
		Release:     ports.Release,
		OnChange:    ports.URLsChanged,
	}
	ports.SetURLFunc(links.URL)
	ctx, cancel := context.WithCancel(context.Background())
	go func() {
		defer crashreport.Recover()
		links.Run(ctx)
	}()
	return func() {
		cancel()
		stopTunnel()
	}
}

// startOpenTunnel opens the OpenTunnel backend. When primary is true it records
// OpenTunnel as the active pairing backend; when false it runs alongside iroh
// solely to provide a public HTTPS URL for webhooks.
func startOpenTunnel(dir, target string, primary, portsOnly bool) (*opentunnel.Manager, func()) {
	manager := &opentunnel.Manager{
		API:           os.Getenv("CONSOLE_TUNNEL_API"),
		Dir:           dir,
		Target:        target,
		Logger:        slog.Default(),
		NoServerRoute: portsOnly,
		OnReady: func(url string) {
			if portsOnly {
				return
			}
			// The account learns this address from the next heartbeat.
			accountService.Refresh()
			if primary {
				slog.Info("remote access ready", "url", url)
			} else {
				slog.Info("webhook tunnel ready", "url", url)
			}
		},
	}
	if err := manager.Start(context.Background()); err != nil {
		if primary {
			slog.Warn("remote access is unavailable", "error", err)
		} else {
			slog.Warn("webhook tunnel is unavailable", "error", err)
		}
		return nil, func() {}
	}
	if primary {
		_ = tunnel.SetBackend(dir, tunnel.BackendOpenTunnel)
		slog.Info("remote access starting", "url", manager.URL())
	} else if !portsOnly {
		slog.Info("webhook tunnel starting", "url", manager.URL())
	}
	return manager, manager.Close
}

// startDebugPprof serves net/http/pprof when CONSOLE_DEBUG_PPROF_ADDR names
// a loopback address (e.g. 127.0.0.1:6060). Anything else — unset, or a
// non-loopback address — stays off: profiling endpoints never bind
// publicly from this flag.
func startDebugPprof() {
	addr := strings.TrimSpace(os.Getenv("CONSOLE_DEBUG_PPROF_ADDR"))
	if addr == "" {
		return
	}
	host, _, err := net.SplitHostPort(addr)
	if err != nil {
		slog.Warn("debug pprof address unparseable, profiling stays off", "addr", addr)
		return
	}
	ip := net.ParseIP(host)
	if ip == nil || !ip.IsLoopback() {
		slog.Warn("debug pprof address is not loopback, profiling stays off", "addr", addr)
		return
	}
	go func() {
		defer crashreport.Recover()
		slog.Info("pprof listening (loopback only)", "addr", addr)
		if err := http.ListenAndServe(addr, nil); err != nil {
			slog.Warn("pprof listener stopped", "error", err)
		}
	}()
}
