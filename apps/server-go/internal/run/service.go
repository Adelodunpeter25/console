// Agent run execution service: active-run tracking, abort, and hub
// lookup. Turn chaining lives in turns.go, queue/steer in queue.go,
// decisions in decisions.go, events in hub.go, notifications in notify.go.
package run

import (
	"context"
	"errors"
	notification "github.com/Adelodunpeter25/console/apps/server-go/internal/services/notification"
	pullrequest "github.com/Adelodunpeter25/console/apps/server-go/internal/services/pull_request"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/usagestats"
	"log/slog"
	"slices"
	"sync"
	"sync/atomic"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/codemode"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/automations"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browser"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browseruse"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/console"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/cua"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/device"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/mcp"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	promptsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/prompt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/simuse"
	terminalsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/webhooks"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/MoeForge/moego/json"
)

var (
	// ErrActive is returned when a run starts while one is already active.
	ErrActive = errors.New("session already has an active run")
	// ErrNoSession is returned when the session does not exist.
	ErrNoSession = errors.New("session not found")
	// ErrQueuedNotFound is returned when a steer-by-id names a prompt that
	// is no longer queued (deleted, edited away, or already drained).
	ErrQueuedNotFound = errors.New("queued prompt not found")
	// Cancel causes distinguish a user Stop (queued prompts are discarded)
	// from a steer (the staged prompt intentionally drains as the next turn).
	errRunAborted = errors.New("run aborted")
	errRunSteered = errors.New("run steered")
)

// Attachment is a base64 image sent with a run prompt.
type Attachment struct {
	Data     string `json:"data"`
	MimeType string `json:"mimeType"`
}

// Prompt mirrors RunPromptDto: one user turn request.
type Prompt struct {
	Text         string
	ContextFiles []string
	ModelID      string
	Provider     string
	ApprovalMode string
	Thinking     string
	Attachments  []Attachment
	Annotations  []types.BrowserAnnotation
	// Synthetic marks a server-initiated wake turn (finished background work
	// continuing an idle session). Its text is built from the claimed work.
	Synthetic bool
	// Source tags server-initiated turns (e.g. "automation", "webhook") so
	// transcripts distinguish them from user-typed prompts.
	Source string
	// SourceProvider is the sending session's provider for inter-session
	// prompts; rides along with Source, display only.
	SourceProvider string
	// SenderSessionID is the session whose agent sent this prompt.
	SenderSessionID string
	// ClientMessageID is the sending client's id for this prompt, the same on
	// every resend, so a retry after a lost response never runs it twice.
	ClientMessageID string
	// queuedIn is the session whose queue holds this prompt.
	queuedIn string
}

type activeRun struct {
	runID  string
	hub    *Hub
	cancel context.CancelCauseFunc
	done   chan struct{}
	pins   *accountPins
}

// Service coordinates agent runs: one active run per session, abort, and
// hub lookup for attaching streams.
type Service struct {
	mu         sync.Mutex
	active     map[string]*activeRun
	settled    map[string]*Hub
	pending    map[string]Prompt
	sends      map[string]*clientSend
	// joinMu keeps a queued prompt from joining a turn while it is being edited
	// or steered.
	joinMu     sync.Mutex
	sessions   *services.SessionService
	// cloud is the server's control-plane client; artifact sharing rides it.
	cloud      *cloudauth.Service
	decisions  *Decisions
	notify     *notification.Service
	bashJobs   *terminalsvc.BashJobManager
	background *background.Manager
	// automations backs the console.automation.* tools and the fire scanner
	// (nil-safe: tools report unavailable and the scanner does nothing).
	automations *automations.Service
	usageStats  *usagestats.Service
	// webhooks backs the console.webhooks.* tools and public webhook ingress.
	webhooks *webhooks.Service
	// savedPrompts backs the console.savedPrompt.* tools.
	savedPrompts *promptsvc.Service
	pulls        *pullrequest.Service
	ports        *terminalsvc.PortRegistry
	scripts      *projectssvc.ProjectScriptsService
	mcp          *mcp.Manager
	prompts      promptCache
	// compactions holds each session's compaction checkpoint so a compacted
	// prefix is reused across turns and runs instead of recomputed.
	compactions compactionStore
	groups      toolGroups
	// recentChats orders the chats with prompts and compactions in memory,
	// least recently used first (guarded by mu).
	recentChats []string
	// cuaManager owns the computer-use driver runtime (nil-safe when the
	// library is absent: runs simply never activate computer use).
	cuaManager *cua.Manager
	// consoleManager owns the console kernel runtime.
	consoleManager *console.Manager
	// githubManager owns the github kernel runtime used by Code Mode.
	githubManager *github.Manager
	// browserManager owns the server-side headless Chromium instance and tabs.
	browserManager *browser.Manager
	// simManager owns the sim kernels that drive simulators and emulators.
	simManager *simuse.Manager
	// browseruseManager owns the /browser-use kernels and their owned tabs.
	browseruseManager *browseruse.Manager
	// previewBrowserManager owns headless Chromium for html preview only. It
	// uses a temporary profile so previews never contend with the shared
	// agent browser profile.
	previewBrowserManager *browser.Manager
	// codemodeManager owns the codemode REPL runtimes.
	codemodeManager *codemode.Manager
	// ctxCache holds the last context-window snapshot per session, keyed
	// by message count so the footer ring never recomputes a walk it
	// already did. Has its own mutex: read on the request path while a
	// run holds s.mu is legal.
	ctxCache contextCache
	// snapshots holds pre-write file content for whole-file overwrite tools
	// (write_file, batchWrite), keyed by session then path. Populated just
	// before such a tool is dispatched and consulted when its result is
	// recorded, since by then the tool has already written the file. Dropped
	// when the run settles.
	snapshots *writeSnapshots
	// suggestCancel aborts a session's in-flight suggestion generation.
	suggestCancel map[string]context.CancelFunc
	// remote reaches the account's other servers, and refuses while that is off.
	remote *remote.Service
	// remoteSkills holds the chats that have read a skill for use on another
	// server, by session and capability.
	remoteSkills sync.Map
	// leftServers names, by chat, the server it worked on when working on other
	// servers was turned off. The agent hears of it until that is on again.
	leftServers sync.Map
	// closing is set when the server shuts down. Runs that end from then on were
	// cut off, and nothing is woken.
	closing atomic.Bool
	// latestPrompts holds, by chat, the client's id of the prompt it worked on
	// last, or "" when that had none.
	latestPrompts sync.Map
	// lastStopped marks the chats whose last run was stopped: the reports they
	// have not read wait for the next turn.
	lastStopped sync.Map
	// temporaryRuns holds, by temporary session, what its last run closes at its
	// very end.
	temporaryRuns sync.Map
	// endedTemporary holds the temporary sessions that nothing may wake again.
	endedTemporary sync.Map
	// away tracks the reports from sessions on other servers.
	away awayReports
	// Lookup resolves a provider id to a backend (overridable in tests).
	Lookup func(id string) (loop.Provider, error)
	// WatchdogTimeout overrides defaultWatchdogTimeout. Zero uses the
	// default; negative disables the watchdog (tests only).
	WatchdogTimeout time.Duration
	// AbortSettleTimeout overrides defaultAbortSettleTimeout. Zero uses the
	// default; negative disables the post-abort force-settle (tests only).
	AbortSettleTimeout time.Duration
}

func NewService(sessions *services.SessionService) *Service {
	s := &Service{active: map[string]*activeRun{}, settled: map[string]*Hub{}, pending: map[string]Prompt{}, sends: map[string]*clientSend{}, sessions: sessions, decisions: newDecisions(), Lookup: providers.Lookup, snapshots: newWriteSnapshots(), cuaManager: cua.NewManager(), consoleManager: console.NewManager(), githubManager: github.NewManager(), simManager: simuse.NewManager(), browserManager: browser.NewManager(), previewBrowserManager: browser.NewManagerWithDir(""), browseruseManager: browseruse.NewManager(), background: background.NewManager()}
	// The MCP manager is attached later (SetMCP, from the routes wiring),
	// so hand the codemode manager a supplier: REPL runtimes built before
	// then must still resolve it per call.
	s.codemodeManager = codemode.NewManager(s.mcpManager, nil)
	s.codemodeManager.SetBusy(s.IsActive)
	s.background.SetListener(s.backgroundWorkListener)
	s.decisions.Notify = func(ctx context.Context, sessionID string, event loop.Event) {
		s.notifyEvent(ctx, sessionID, event)
		// A pending question pauses the run until the user
		// answers, so the session reads as needing attention rather than
		// working. It flips back on resolve — see resolveDecision.
		if event.Kind == loop.EventAskQuestion {
			s.finishRun(sessionID, "needs_attention")
		}
	}
	if s.browserManager != nil {
		s.browserManager.OnTabsChanged = s.NotifyBrowserTabs
		s.browserManager.OnHandBack = s.browserHandedBack
	}
	return s
}

// SetNotifications attaches the bus for attention/done banners (nil-safe
// when unset).
func (s *Service) SetNotifications(n *notification.Service) {
	s.mu.Lock()
	s.notify = n
	s.mu.Unlock()
}

// SetCloud attaches the control-plane client artifact sharing rides.
func (s *Service) SetCloud(c *cloudauth.Service) {
	s.mu.Lock()
	s.cloud = c
	s.mu.Unlock()
}

// cloudAuth returns the control-plane client, nil-safe for capability loads
// that run without a service.
func (s *Service) cloudAuth() *cloudauth.Service {
	if s == nil {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.cloud
}

// SetBashJobs attaches the background-job manager backing the per-run
// bash/bashJob tools (nil-safe when unset: background mode reports
// unavailable, matching the unbound DefaultTools() instances).
func (s *Service) SetBashJobs(j *terminalsvc.BashJobManager) {
	s.mu.Lock()
	s.bashJobs = j
	work := s.background
	s.mu.Unlock()
	if j != nil && work != nil {
		j.SetBackgroundWorkManager(work)
	}
}

func (s *Service) SetBackgroundWorkManager(work *background.Manager) {
	s.mu.Lock()
	s.background = work
	s.mu.Unlock()
	if work != nil {
		work.SetListener(s.backgroundWorkListener)
	}
	s.mu.Lock()
	jobs := s.bashJobs
	s.mu.Unlock()
	if jobs != nil {
		jobs.SetBackgroundWorkManager(work)
	}
}

func (s *Service) backgroundWorkListener(event background.Event) {
	s.mu.Lock()
	ar := s.active[event.Work.SessionID]
	s.mu.Unlock()
	if ar != nil {
		ar.hub.Broadcast(loop.Event{Kind: loop.EventBackgroundWork, Message: event})
	}
	if bus := s.notifier(); bus != nil {
		bus.Push(BackgroundWorkNotification(event.Work.SessionID))
	}
	switch event.Work.Status {
	case background.StatusCompleted, background.StatusFailed, background.StatusTimedOut, background.StatusCancelled:
		s.wakeIfIdle(event.Work.SessionID)
	}
}

func (s *Service) BackgroundWorkManager() *background.Manager {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.background
}

// BashJobs exposes the process-wide background job manager so read-only
// routes can page a detached shell's output without starting a run.
func (s *Service) BashJobs() *terminalsvc.BashJobManager {
	return s.bashJobManager()
}

func (s *Service) bashJobManager() *terminalsvc.BashJobManager {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.bashJobs == nil {
		// Self-healing default: a service nobody wired with SetBashJobs
		// still gets working background jobs, so background=true and the
		// lazy bashJob auto-load behave the same everywhere. The daemon
		// always sets a manager (with the port registry) before the first
		// run; this fallback only covers bare constructions. nil ports just
		// disables live dev-server detection.
		s.bashJobs = terminalsvc.NewBashJobManager(nil)
	}
	return s.bashJobs
}

// SetPorts attaches the port registry backing the per-run ports tool.
func (s *Service) SetPorts(p *terminalsvc.PortRegistry) {
	s.mu.Lock()
	s.ports = p
	manager := s.consoleManager
	s.mu.Unlock()
	if manager != nil {
		manager.SetPorts(p)
	}
}

// SetProjectScripts attaches the script service to the console kernel.
func (s *Service) SetProjectScripts(scripts *projectssvc.ProjectScriptsService) {
	s.mu.Lock()
	s.scripts = scripts
	manager := s.consoleManager
	s.mu.Unlock()
	if manager != nil {
		manager.SetScripts(scripts)
	}
}

// SetConsoleServices attaches the project and session facades used by the
// console kernel's discovery and session-control methods.
func (s *Service) SetConsoleServices(projects *projectssvc.ProjectService) {
	s.mu.Lock()
	manager, sessions := s.consoleManager, s.sessions
	s.mu.Unlock()
	if manager != nil {
		manager.SetSessions(sessions, projects, s.IsActive, s.stopFromSession, s.startConsoleSession, s.promptFromSession, console.QueueControl{Get: s.consoleQueued, Clear: s.ClearQueuedPrompt})
		manager.SetBoxProvision(s.StartBoxProvision)
		manager.SetWorktreeLaunch(s.StartWorktreeLaunch)
		manager.SetSettled(s.NotifySessionSettled)
		manager.SetDeleted(s.answerDeleted)
		manager.SetBackgroundWork(s.BackgroundWorkManager)
		manager.SetAutomations(s.automationStore())
		manager.SetWebhooks(s.webhookStore())
	}
}

func (s *Service) startConsoleSession(sessionID, text, source, sourceProvider, sender, modelID, provider, approval, thinking string) error {
	_, err := s.StartRun(sessionID, Prompt{Text: text, Source: source, SourceProvider: sourceProvider, SenderSessionID: sender, ModelID: modelID, Provider: provider, ApprovalMode: approval, Thinking: thinking})
	return err
}

// SetMCP attaches the MCP manager backing Code Mode's top-level mcp methods.
func (s *Service) SetMCP(m *mcp.Manager) {
	s.mu.Lock()
	s.mcp = m
	s.mu.Unlock()
}

// SetDevices attaches the device service whose SDK client the sim kernel drives.
func (s *Service) SetDevices(d *device.Service) {
	s.simManager.SetDevices(d)
	s.simManager.SetBackgroundWork(s.BackgroundWorkManager)
}

// SetPullRequests attaches the pull-request service backing github.pr.*
// (the HTTP routes serve the same service).
func (s *Service) SetPullRequests(pulls *pullrequest.Service) {
	s.mu.Lock()
	s.pulls = pulls
	pulls.Wake = func(w pullrequest.Wake) {
		if _, err := s.promptSessionWithSource(w.SessionID, w.Prompt, "webhook", "", "", "", "", ""); err != nil {
			slog.Warn("github pr wake failed", "session", w.SessionID, "error", err)
		}
	}
	manager := s.githubManager
	s.mu.Unlock()
	if manager != nil {
		manager.SetPullRequests(pulls)
	}
}

func (s *Service) mcpManager() *mcp.Manager {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.mcp
}

func (s *Service) notifier() *notification.Service {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.notify
}

// BrowserManager returns the server-side headless browser manager.
func (s *Service) BrowserManager() *browser.Manager {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.browserManager
}

// CodemodeManager returns the codemode session runtime manager.
func (s *Service) CodemodeManager() *codemode.Manager {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.codemodeManager
}

// SessionExists reports whether the session is live (present and not
// soft-deleted). Used by routes that only need existence, not content.
func (s *Service) SessionExists(sessionID string) bool {
	if s == nil || s.sessions == nil {
		return false
	}
	header, err := s.sessions.Header(sessionID)
	return err == nil && header != nil
}

// SessionRecordExists reports whether the session row still exists, including
// a soft-deleted chat that can still be restored. The paste sweeper uses this:
// deleting the files of a trashed chat would make a restore lose attachments.
func (s *Service) SessionRecordExists(sessionID string) bool {
	if s == nil || s.sessions == nil {
		return false
	}
	header, err := s.sessions.HeaderIncludingDeleted(sessionID)
	if err != nil {
		// A database hiccup is not proof the chat is gone; keeping its files is
		// safer than deleting a live chat's attachments.
		return true
	}
	return header != nil
}

// IsActive reports whether the session has an in-flight run.
func (s *Service) IsActive(sessionID string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	_, ok := s.active[sessionID]
	return ok
}

// Busy reports whether the server is doing work a restart would lose: an
// in-flight run, a queued prompt, a background job or subagent, or a managed
// script. Open terminals deliberately do not count.
func (s *Service) Busy() bool {
	s.mu.Lock()
	busy := len(s.active) > 0
	queued := map[string]bool{}
	for _, dto := range s.pending {
		queued[dto.queuedIn] = true
	}
	jobs, scripts, work := s.bashJobs, s.scripts, s.background
	s.mu.Unlock()
	if busy {
		return true
	}
	// A prompt behind a question to the user is saved and may stay for days.
	for sessionID := range queued {
		if !s.waiting(sessionID) {
			return true
		}
	}
	return (jobs != nil && jobs.AnyRunning()) ||
		(scripts != nil && scripts.AnyRunning()) ||
		(work != nil && work.AnyRunning())
}

// Hub returns the live hub for a session, or nil when no run is active.
func (s *Service) Hub(sessionID string) *Hub {
	s.mu.Lock()
	defer s.mu.Unlock()
	if ar, ok := s.active[sessionID]; ok {
		return ar.hub
	}
	return nil
}

// Broadcast sends an event to the session's active run hub, if any.
func (s *Service) Broadcast(sessionID string, event loop.Event) {
	if hub := s.Hub(sessionID); hub != nil {
		hub.Broadcast(event)
	}
}

// unsettleOnSend clears the settled mark when a prompt arrives (decision 3 of
// settled-chats.md): a conversation you are still using must never sit in the
// collapsed Settled section. Best-effort — a failure here is logged, never
// returned, because the chat must still answer even if the mark survives.
// Steer reaches this through QueuePrompt.
func (s *Service) unsettleOnSend(sessionID string) {
	unsettled, err := s.sessions.Unsettle(sessionID)
	if err != nil {
		slog.Warn("unsettle on send failed", "session", sessionID, "error", err)
		return
	}
	if unsettled {
		slog.Info("settled chat unsettled by send", "session", sessionID)
	}
	if _, err := s.sessions.Unsnooze(sessionID); err != nil {
		slog.Warn("unsnooze on send failed", "session", sessionID, "error", err)
	}
}

// StartRun validates the first turn and drives the run chain in the
// background, returning the hub immediately for streaming. Staged prompts
// drain as further turns on the same hub (see execute).
func (s *Service) StartRun(sessionID string, dto Prompt) (*Hub, error) {
	if err := s.moveLock(sessionID); err != nil {
		return nil, err
	}
	s.mu.Lock()
	if _, ok := s.active[sessionID]; ok {
		s.mu.Unlock()
		return nil, ErrActive
	}
	s.mu.Unlock()

	header, err := s.sessions.Header(sessionID)
	if err != nil {
		return nil, err
	}
	if header == nil {
		return nil, ErrNoSession
	}
	// Only the user can answer a question; anyone else's prompt queues behind it.
	if (dto.Source != "" || dto.Synthetic) && s.needsAnswer(sessionID) {
		return nil, ErrActive
	}
	if !dto.Synthetic {
		s.endedTemporary.Delete(sessionID)
	} else if s.endedForGood(sessionID) {
		return nil, ErrActive
	}
	// The send itself is the un-settle: it happens before the run starts, so
	// the event stream that follows already reflects the chat as active.
	s.unsettleOnSend(sessionID)
	s.cancelSuggestions(sessionID)
	// Fail fast on an unknown provider before streaming starts. The
	// validated instance is reused for the first turn; later turns
	// re-resolve only when the staged prompt switches provider.
	providerID := dto.Provider
	if providerID == "" {
		providerID = header.Provider
	}
	firstProvider, err := s.Lookup(providerID)
	if err != nil {
		return nil, err
	}

	hub := NewHub()
	ctx, cancel := context.WithCancelCause(context.Background())
	done := make(chan struct{})
	runID := "run_" + randomHex(16)
	s.mu.Lock()
	// Re-check under lock: a concurrent StartRun may have won the race.
	if _, ok := s.active[sessionID]; ok {
		s.mu.Unlock()
		cancel(errRunAborted)
		return nil, ErrActive
	}
	// Listed before these are looked at again: a move, or the end of a temporary
	// session, that begins meanwhile either finds this run or is found here.
	pins := &accountPins{}
	if header.Temporary && header.ParentSessionID != nil {
		// It works for the run that started it, so on that run's accounts.
		if starter := s.active[*header.ParentSessionID]; starter != nil && starter.pins != nil {
			pins = starter.pins
		}
	}
	if header.Temporary {
		s.temporaryRuns.Store(sessionID, done)
	}
	s.active[sessionID] = &activeRun{runID: runID, hub: hub, cancel: cancel, done: done, pins: pins}
	s.mu.Unlock()
	err = s.moveLock(sessionID)
	if err == nil && s.endedForGood(sessionID) {
		err = ErrActive
	}
	if err != nil {
		s.mu.Lock()
		delete(s.active, sessionID)
		s.mu.Unlock()
		cancel(errRunAborted)
		close(done)
		return nil, err
	}
	if stop, ok := compacting.Load(sessionID); ok {
		stop.(context.CancelFunc)()
	}
	s.lastStopped.Delete(sessionID)
	s.startChildRun(header, runID, dto)
	s.sessions.PublishToStarters(sessionID)
	if !dto.Synthetic {
		s.latestPrompts.Store(sessionID, dto.ClientMessageID)
	}

	go func() {
		defer crashreport.Recover()
		s.execute(ctx, sessionID, runID, dto, firstProvider, providerID, hub, done, pins)
	}()
	go func() {
		defer crashreport.Recover()
		s.watchRun(sessionID, hub, done)
	}()
	return hub, nil
}

// Abort cancels the active run. The run goroutine owns hub/session
// lifecycle, so the entry is removed when it settles — never here, or a
// second run could start on a still-draining session. Stop ends this run
// and its detached bash jobs and background/promoted subagents, but queued
// prompts survive: each starts as its own run once the slot frees.
func (s *Service) Abort(sessionID string) bool {
	aborted := s.abortRun(sessionID, errRunAborted)
	s.stopDetached(sessionID)
	return aborted
}

func (s *Service) abortRun(sessionID string, cause error) bool {
	ar := s.cancelActive(sessionID, cause)
	if ar == nil {
		return false
	}
	// Stop is terminal, and the settled run goroutine can be slow to reach
	// its terminal branch (or never get there if a provider stream wedges —
	// the watchdog then closes the hub without a status write). Write the
	// status here so session lists stop showing "working" for an aborted
	// run; a verdict of needs_attention was never right for a user stop.
	s.setStatus(sessionID, "done")
	s.decisions.RejectAllForSession(sessionID, "Run aborted")
	s.armAbortSettle(sessionID, ar)
	slog.Info("run aborted", "session", sessionID)
	return true
}

// stopDetached ends the shells, background/promoted subagents and temporary
// sessions of a session.
// They outlive the run that started them, so this is needed even when no run is
// active.
func (s *Service) stopDetached(sessionID string) {
	if jobs := s.bashJobManager(); jobs != nil {
		jobs.KillOwnedBy(sessionID)
	}
	if work := s.BackgroundWorkManager(); work != nil {
		if session.PilotEnabled() {
			// Sessions on other servers go on, and still report.
			work.CancelLocalOwnedBy(sessionID)
		} else {
			work.CancelOwnedBy(sessionID)
		}
	}
	if s.remote != nil {
		s.remote.StopChat(sessionID)
	}
	s.stopTemporary(sessionID)
}

// AbortAll cancels every active run (server shutdown). It signals cancellation
// and waits briefly for in-flight runs to settle and persist cancelled tool results.
func (s *Service) AbortAll() {
	s.closing.Store(true)
	s.mu.Lock()
	ids := make([]string, 0, len(s.active))
	dones := make([]chan struct{}, 0, len(s.active))
	for id, ar := range s.active {
		ids = append(ids, id)
		dones = append(dones, ar.done)
	}
	s.mu.Unlock()
	for _, id := range ids {
		s.Abort(id)
	}
	timeout := time.After(2 * time.Second)
wait:
	for _, done := range dones {
		select {
		case <-done:
		case <-timeout:
			break wait
		}
	}
	if s.browserManager != nil {
		s.browserManager.Close()
	}
	if s.previewBrowserManager != nil {
		s.previewBrowserManager.Close()
	}
	_ = s.cuaManager.Close()
}

// SetDecisionTimeout overrides how long question/approval waits block
// (tests; zero restores the default).
func (s *Service) SetDecisionTimeout(d time.Duration) {
	s.decisions.mu.Lock()
	s.decisions.Timeout = d
	s.decisions.mu.Unlock()
}

// resolveDecision flips a session back to working once the user answers a
// pending decision, so a run that is still going stops reading as
// "needs attention". Guarded on IsActive: the decision may resolve as the run
// is settling, and a late flip must not revive a finished session. Runs that
// stop for another reason (abort, failure) settle at the terminal frame.
func (s *Service) resolveDecision(sessionID string) {
	if s.IsActive(sessionID) {
		s.setStatus(sessionID, "working")
	}
}

// PendingQuestions returns all currently unanswered ask-questions for a session,
// those whose run has ended included.
func (s *Service) PendingQuestions(sessionID string) []tools.AskQuestionRequest {
	pending := s.decisions.PendingQuestionsForSession(sessionID)
	for _, q := range s.savedQuestions(sessionID) {
		var req tools.AskQuestionRequest
		if q.Answer != "" || json.Unmarshal([]byte(q.Request), &req) != nil {
			continue
		}
		if !slices.ContainsFunc(pending, func(known tools.AskQuestionRequest) bool { return known.RequestID == q.ID }) {
			pending = append(pending, req)
		}
	}
	return pending
}

// AnswerQuestion resolves a pending ask-question for a session.
func (s *Service) AnswerQuestion(sessionID, requestID string, answer tools.AskAnswer) bool {
	if !s.decisions.AnswerQuestion(sessionID, requestID, answer) {
		return s.answerSaved(sessionID, requestID, answer)
	}
	s.resolveDecision(sessionID)
	s.Broadcast(sessionID, loop.Event{Kind: loop.EventQuestionResolved, Text: requestID})
	return true
}
