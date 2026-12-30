// Fiber API surface.
package routes

import (
	"context"
	device "github.com/Adelodunpeter25/console/apps/server-go/internal/services/device"
	draft "github.com/Adelodunpeter25/console/apps/server-go/internal/services/draft"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/egress"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/favorite"
	filecomment "github.com/Adelodunpeter25/console/apps/server-go/internal/services/file_comment"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/layout"
	notification "github.com/Adelodunpeter25/console/apps/server-go/internal/services/notification"
	prompt "github.com/Adelodunpeter25/console/apps/server-go/internal/services/prompt"
	pullrequest "github.com/Adelodunpeter25/console/apps/server-go/internal/services/pull_request"
	settings "github.com/Adelodunpeter25/console/apps/server-go/internal/services/settings"
	skills "github.com/Adelodunpeter25/console/apps/server-go/internal/services/skills"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/usagestats"
	"log/slog"
	"strings"
	"time"

	"github.com/gofiber/fiber/v3"
	"github.com/gofiber/fiber/v3/middleware/compress"
	"github.com/gofiber/fiber/v3/middleware/recover"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/accounts"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/auth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/fff"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/usage"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/automations"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/computer"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/mcp"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/stt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/webhooks"
)

type Config struct {
	DB            *db.DB
	Watch         *fs.FsWatchService
	Ports         *terminal.PortRegistry
	Egress        *egress.Service
	Remote        *remote.Service
	Notifications *notification.Service
	// TokenIssuer mints the device tokens the pairing flow hands out.
	// Nil builds one internally (persistent secret, ephemeral fallback).
	TokenIssuer *auth.TokenIssuer
	// Identity is the server's public identity, reported in the pairing
	// responses so a client can confirm which machine it paired with.
	Identity auth.ServerIdentity
	// Account verifies Console account tokens and links this server to an
	// account. Nil disables both.
	Account *cloudauth.Service
	// StorageDir is where the account credential lives.
	StorageDir string
	// CrashedAt is when the previous server process crashed, zero when this
	// one was started normally.
	CrashedAt time.Time
}

func New(cfg Config) (*fiber.App, *run.Service, func()) {
	app := fiber.New(fiber.Config{
		AppName:     "console-server-go",
		IdleTimeout: 5 * time.Minute,
		ReadTimeout: 0,
		// fasthttp's WriteTimeout is an absolute deadline from the start of
		// the response, not an idle timeout — it silently kills SSE run
		// streams once elapsed even while the connection is still active.
		// Agent turns (extended thinking, long tool loops) routinely run
		// past any fixed window, so leave writes unbounded.
		WriteTimeout: 0,
		// Params/body strings otherwise alias fasthttp's reused buffers and
		// get overwritten by later requests; run goroutines outlive their
		// handler, so a mutated session id silently dropped persistence.
		Immutable: true,
		BodyLimit: maxBodyBytes,
	})
	app.Use(recover.New(recover.Config{
		EnableStackTrace: true,
		StackTraceHandler: func(_ fiber.Ctx, e interface{}) {
			crashreport.Report(e)
		},
	}))

	app.Use(compress.New(compress.Config{
		Next: func(c fiber.Ctx) bool {
			// SSE uses SetBodyStreamWriter; the Next hook runs before handlers
			// set Content-Type, so exclude streams by path instead. /run is a
			// POST so plain paths stay compressible.
			path := c.Path()
			// Media is already compressed; compressing a full PDF or download
			// only burns CPU and drops Content-Length.
			if path == "/api/fs/file/media" || path == "/api/fs/file/download" {
				return true
			}
			return path == "/api/events" ||
				strings.HasSuffix(path, "/stream") ||
				strings.HasSuffix(path, "/watch") ||
				(c.Method() == fiber.MethodPost && strings.HasSuffix(path, "/run"))
		},
	}))

	// Before every route and the auth gate, so a preflight carries no token.
	app.Use(corsMiddleware())

	app.Get("/health", func(c fiber.Ctx) error {
		return c.JSON(fiber.Map{"status": "ok"})
	})
	RegisterVersionRoutes(app)

	// Authentication is protected by default. Pairing and webhook ingress are
	// registered above this boundary; webhooks authenticate per-subscription
	// via secret/HMAC rather than a device token.
	var runSvc *run.Service
	RegisterWebhookRoutes(app, func(topic, subID string, headers map[string]string, queryToken string, body []byte) (int, error) {
		if runSvc == nil {
			return 0, run.ErrWebhooksUnavailable
		}
		return runSvc.DeliverWebhook(topic, subID, headers, queryToken, body)
	})
	tokenIssuer := cfg.TokenIssuer
	if tokenIssuer == nil {
		tokenIssuer = auth.NewTokenIssuer()
	}
	authManager := auth.NewManager(cfg.DB, tokenIssuer)
	authManager.Identity = cfg.Identity
	if cfg.Account != nil {
		authManager.Account = func(token string) (string, int64, bool) {
			claims, ok := cfg.Account.Authenticate(token)
			return claims.Device, claims.Exp, ok
		}
	}
	app.Server().HeaderReceived = limitBody(authManager)
	RegisterPairingRoutes(app, authManager)
	app.Use(RequireDeviceToken(authManager))
	RegisterAccountRoutes(app, cfg.Account, func() string { return cfg.Identity.Name }, cfg.StorageDir)
	RegisterEgressRoutes(app, cfg.Egress, cfg.Account)
	RegisterRemoteServerRoutes(app, cfg.Remote)
	RegisterMoveRoutes(app, cfg.Remote)
	RegisterFeatureRoutes(app, cfg.Remote)

	RegisterFavoriteRoutes(app, favorite.NewService(cfg.DB))
	promptStore := prompt.NewService(cfg.DB)
	RegisterPromptRoutes(app, promptStore)
	draftService := draft.NewService(cfg.DB)
	RegisterDraftRoutes(app, draftService)
	RegisterLayoutRoutes(app, layout.NewService(cfg.DB))
	RegisterFileCommentRoutes(app, filecomment.NewService(cfg.DB))
	RegisterPortRoutes(app, cfg.Ports)
	RegisterSettingsRoutes(app, settings.NewService())
	RegisterFsRoutes(app, fs.NewFsService(), cfg.Watch)
	gitSvc := git.NewGitService()
	RegisterGitRoutes(app, gitSvc, cfg.Watch)
	projects := projectssvc.NewProjectService(cfg.DB)
	ptyManager := terminal.NewPtyManager(cfg.Ports, func(cwd string) string {
		project, err := projects.GetByDir(cwd)
		if err != nil {
			return ""
		}
		return project.ID
	})
	RegisterTerminalRoutes(app, ptyManager)
	RegisterComputerRoutes(app, nil)
	scriptsSvc := projectssvc.NewProjectScriptsService(projectssvc.NewProjectService(cfg.DB), cfg.Ports)
	RegisterScriptRoutes(app, scriptsSvc)
	RegisterProjectRoutes(app, projectssvc.NewProjectService(cfg.DB), projectssvc.NewProjectBootstrapService(), func() { runSvc.WakeOwed() })
	RegisterProjectBranchRoutes(app, projects, cfg.Watch)
	RegisterRepoTaskRoutes(app, projects, projectssvc.NewProjectBootstrapService(), services.NewSessionService(cfg.DB))
	// One shared usage instance: auth-driven account mutations invalidate
	// the same cache the usage routes read from.
	usageSvc := usage.NewService()
	RegisterUsageRoutes(app, usageSvc)
	usageStats := usagestats.NewService(cfg.DB)
	RegisterUsageStatsRoutes(app, usageStats)
	prSvc := pullrequest.NewService(projects, cfg.DB)
	prSvc.BaseURL = defaultWebhookBaseURL
	prSvc.OnLinked = func(owner, repo string) {
		ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		prSvc.EnsureRepoHook(ctx, owner, repo)
	}
	RegisterPullRequestRoutes(app, prSvc)
	authSvc := auth.NewAuthService()
	authSvc.Usage = usageSvc
	RegisterAuthRoutes(app, authSvc)
	// The old freely-mintable token endpoint is intentionally removed. Device
	// tokens can only be issued through a consumed pairing grant.
	RegisterIntegrationRoutes(app)
	RegisterSttRoutes(app, stt.NewClient(""))
	RegisterGitHubRoutes(app)
	registerProviderRoutes(app, favorite.NewService(cfg.DB))
	runSvc = run.NewService(services.NewSessionService(cfg.DB))
	runSvc.SetNotifications(cfg.Notifications)
	runSvc.SetUsageStats(usageStats)
	bashJobs := terminal.NewBashJobManager(cfg.Ports)
	runSvc.SetBashJobs(bashJobs)
	runSvc.SetPorts(cfg.Ports)
	runSvc.SetProjectScripts(scriptsSvc)
	autoStore := automations.New(cfg.DB.Global())
	webhookStore := webhooks.New(cfg.DB.Global())
	runSvc.SetAutomations(autoStore)
	runSvc.SetSavedPrompts(promptStore)
	runSvc.SetWebhooks(webhookStore)
	runSvc.SetWebhookBaseURL(defaultWebhookBaseURL)
	runSvc.SetConsoleServices(projects)
	runSvc.SetPullRequests(prSvc)
	if cfg.Remote != nil {
		cfg.Remote.Runner, cfg.Remote.Facts = runSvc.RemoteRunner(), runSvc.RemoteFacts
		cfg.Remote.Chats = runSvc.MovableChats(projects)
		cfg.Remote.Sessions = runSvc.RemoteSessions(projects)
		runSvc.SetRemote(cfg.Remote)
	}
	RegisterAutomationRoutes(app, autoStore)
	RegisterWebhookManagementRoutes(app, webhookStore, defaultWebhookBaseURL)
	wakeSessions := runSvc.ResumeChildren()
	stopAutomationScanner := runSvc.StartAutomationScanner()
	stopPRWatcher := prSvc.StartWatcher()
	mcpManager := mcp.NewManager(mcp.NewConfigStore(""), mcp.NewCredentialStore(""), nil)
	runSvc.SetMCP(mcpManager)
	go func() {
		defer crashreport.Recover()
		mcpManager.AutoConnect()
	}()
	sessionService := services.NewSessionService(cfg.DB)
	registerMCPRoutes(app, mcpManager, func(sessionID, messageID, callID string) *consolev1.McpAppPart {
		res, err := sessionService.ToolResult(sessionID, messageID, callID)
		if err != nil {
			return nil
		}
		return res.GetMcpApp()
	})
	RegisterEventRoutes(app, authManager, newCrashNotice(cfg.CrashedAt, cfg.Identity.Name), func(sessionID string) (string, bool) {
		header, err := sessionService.Header(sessionID)
		if err != nil || header == nil {
			return "", false
		}
		if header.Temporary {
			return "", true
		}
		raw, err := protoMarshal.Marshal(sessionHeaderToProto(*header, runSvc.IsActive(sessionID)))
		if err != nil {
			return "", false
		}
		return string(raw), false
	})
	RegisterJobRoutes(app)
	RegisterSessionRoutes(app, sessionService, runSvc)
	RegisterPilotRoutes(app, projectssvc.NewProjectService(cfg.DB), sessionService, runSvc)
	RegisterBootstrapRoutes(app, sessionService, runSvc, draftService)
	RegisterWorktreeLaunchRoutes(app, services.NewSessionService(cfg.DB), runSvc)
	RegisterPromptLaunchRoutes(app, services.NewSessionService(cfg.DB), runSvc)
	RegisterBoxLaunchRoutes(app, services.NewSessionService(cfg.DB), runSvc)
	registerWorktreeRoutes(app, services.NewSessionService(cfg.DB), git.NewWorktreeService())
	// The provider account store backs multi-account support. Configure
	// also migrates the legacy single-credential files; a failure here must
	// not block boot — providers keep working off their legacy files
	// (docs/plan/provider-accounts.md §8).
	if err := accounts.Configure(cfg.DB); err != nil {
		slog.Warn("provider account store unavailable", "error", err)
	}
	fffManager := fff.NewManager()
	if fffManager.Enabled() {
		slog.Info("fff file-search index enabled")
	} else if err := fff.Load(); err != nil {
		slog.Warn("fff file-search index disabled, using walk fallback", "error", err)
	} else {
		slog.Warn("fff file-search index disabled, using walk fallback")
	}
	fs.SetFffManager(fffManager)
	tools.SetFffManager(fffManager)
	RegisterRunRoutes(app, runSvc)
	RegisterPasteRoutes(app, runSvc)
	RegisterUploadRoutes(app, runSvc)
	registerMiscRoutes(app)
	deviceSvc := device.NewService()
	registerDeviceRoutes(app, deviceSvc)
	runSvc.SetDevices(deviceSvc)
	deviceSvc.ShutdownUnused(func() time.Duration {
		return time.Duration(settings.NewService().Load().Devices.ShutdownAfterMinutes) * time.Minute
	}, runSvc.Busy)
	registerAssistRoutes(app, services.NewSessionService(cfg.DB), fs.NewFsService(), skills.NewService())
	registerChromeImportRoutes(app, runSvc.BrowserManager())
	RegisterBrowserRoutes(app, runSvc.BrowserManager())

	slog.Info("api routes registered")
	// shutdown stops every process the server owns: in-flight agent runs,
	// detached background bash jobs, terminal PTYs, the headless desktop, and
	// managed project scripts. Called once, after the HTTP listener drains, so
	// "stop the server" really means stop everything — not just the API.
	shutdown := func() {
		// End every stream first: a fasthttp shutdown waits for connections
		// to go idle, and an SSE loop never does that on its own.
		closeStreams()
		stopAutomationScanner()
		stopPRWatcher()
		runSvc.AbortAll()
		bashJobs.KillAll()
		ptyManager.KillAll()
		scriptsSvc.StopAll()
		computer.Default().Close()
		fffManager.CloseAll()
		mcpManager.CloseAll()
		_ = deviceSvc.Close()
	}
	// Serve owns all listener lifecycle; routes hands back the shutdown that
	// stops everything the server owns.
	go wakeSessions()
	return app, runSvc, shutdown
}
