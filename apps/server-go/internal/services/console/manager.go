// Manager owns the console kernel runtime and turns its method inventory
// into harness tools. The console kernel gives the agent a control plane over
// the desktop app: run project scripts, manage ports, spawn sessions, inspect
// and steer them.
package console

import (
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	terminalsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/automations"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	promptsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/prompt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/webhooks"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// Manager hands out per-session console kernels.
type Manager struct {
	mu             sync.Mutex
	js             *jskernel.Cache[*Runtime]
	stopped        bool
	ports          *terminalsvc.PortRegistry
	scripts        *projectssvc.ProjectScriptsService
	sessions       *services.SessionService
	projects       *projectssvc.ProjectService
	servers        *remote.Service
	automations    *automations.Service
	savedPrompts   *promptsvc.Service
	webhooks       *webhooks.Service
	webhookBaseURL func() string
	active         func(string) bool
	settled        func(string)
	deleted        func(string)
	start          StartFunc
	boxProvision   func(sessionID, source string, prompt services.LaunchPrompt)
	worktreeLaunch func(sessionID string, spec types.CreateWorktreeSpec, prompt services.LaunchPrompt)
	abort          func(string) bool
	prompt         PromptFunc
	queue          QueueControl
	work           func() *background.Manager
}

// maxConsoleRuntimes caps live session kernels.
const maxConsoleRuntimes = 16

// NewManager returns a manager for console kernels.
func NewManager() *Manager {
	return &Manager{js: jskernel.NewCache[*Runtime](maxConsoleRuntimes)}
}

// SetPorts attaches the shared port registry used by console.ports.
func (m *Manager) SetPorts(registry *terminalsvc.PortRegistry) {
	m.mu.Lock()
	m.ports = registry
	m.mu.Unlock()
}

func (m *Manager) portRegistry() *terminalsvc.PortRegistry {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.ports
}

// SetScripts attaches the project script service used by console.scripts.
func (m *Manager) SetScripts(scripts *projectssvc.ProjectScriptsService) {
	m.mu.Lock()
	m.scripts = scripts
	m.mu.Unlock()
}

func (m *Manager) scriptService() *projectssvc.ProjectScriptsService {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.scripts
}

// SetAutomations attaches the store behind console.automation.*. Nil (never
// set, or tests) leaves the methods reporting unavailable.
func (m *Manager) SetAutomations(store *automations.Service) {
	m.mu.Lock()
	m.automations = store
	m.mu.Unlock()
}

func (m *Manager) automationStore() *automations.Service {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.automations
}

// SetSavedPrompts attaches the store behind console.savedPrompt.*. Nil (never
// set, or tests) leaves the methods reporting unavailable.
func (m *Manager) SetSavedPrompts(store *promptsvc.Service) {
	m.mu.Lock()
	m.savedPrompts = store
	m.mu.Unlock()
}

func (m *Manager) savedPromptStore() *promptsvc.Service {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.savedPrompts
}

// SetWebhooks attaches the store behind console.webhooks.*.
func (m *Manager) SetWebhooks(store *webhooks.Service) {
	m.mu.Lock()
	m.webhooks = store
	m.mu.Unlock()
}

func (m *Manager) webhookStore() *webhooks.Service {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.webhooks
}

// SetWebhookBaseURL attaches a resolver for the server's public webhook base URL.
func (m *Manager) SetWebhookBaseURL(fn func() string) {
	m.mu.Lock()
	m.webhookBaseURL = fn
	m.mu.Unlock()
}

func (m *Manager) webhookBaseURLFn() func() string {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.webhookBaseURL
}

// SetSessions attaches session and project services plus run hooks used by the
// console session control surface.
func (m *Manager) SetSessions(sessions *services.SessionService, projects *projectssvc.ProjectService, active func(string) bool, abort func(string) bool, start StartFunc, prompt PromptFunc, queue QueueControl) {
	m.mu.Lock()
	m.sessions, m.projects, m.active, m.abort, m.start, m.prompt, m.queue = sessions, projects, active, abort, start, prompt, queue
	m.mu.Unlock()
}

func (m *Manager) sessionConfig() (*services.SessionService, *projectssvc.ProjectService, func(string) bool, func(string) bool, StartFunc, PromptFunc, QueueControl) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.sessions, m.projects, m.active, m.abort, m.start, m.prompt, m.queue
}

// SetBoxProvision attaches the run service's box-launch flow used by
// console.session.create with box:true.
func (m *Manager) SetBoxProvision(fn func(sessionID, source string, prompt services.LaunchPrompt)) {
	m.mu.Lock()
	m.boxProvision = fn
	m.mu.Unlock()
}

func (m *Manager) boxProvisionFn() func(sessionID, source string, prompt services.LaunchPrompt) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.boxProvision
}

// SetWorktreeLaunch attaches the run service's flow that makes a worktree in the
// background.
func (m *Manager) SetWorktreeLaunch(fn func(sessionID string, spec types.CreateWorktreeSpec, prompt services.LaunchPrompt)) {
	m.mu.Lock()
	m.worktreeLaunch = fn
	m.mu.Unlock()
}

func (m *Manager) worktreeLaunchFn() func(sessionID string, spec types.CreateWorktreeSpec, prompt services.LaunchPrompt) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.worktreeLaunch
}

// SetServers attaches the account's other servers.
func (m *Manager) SetServers(servers *remote.Service) {
	m.mu.Lock()
	m.servers = servers
	m.mu.Unlock()
}

func (m *Manager) remoteServers() *remote.Service {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.servers
}

// SetDeleted attaches what follows console.session.delete.
func (m *Manager) SetDeleted(fn func(string)) {
	m.mu.Lock()
	m.deleted = fn
	m.mu.Unlock()
}

func (m *Manager) deletedFn() func(string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.deleted
}

// SetSettled attaches the cleanup that follows console.session.settle.
func (m *Manager) SetSettled(fn func(string)) {
	m.mu.Lock()
	m.settled = fn
	m.mu.Unlock()
}

func (m *Manager) settledFn() func(string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.settled
}

// SetBackgroundWork attaches the background-work manager used by
// console.sessions.wait(). It takes a getter because the run service can swap
// its manager.
func (m *Manager) SetBackgroundWork(work func() *background.Manager) {
	m.mu.Lock()
	m.work = work
	m.mu.Unlock()
}

func (m *Manager) backgroundWork() func() *background.Manager {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.work
}

// sessionRuntime returns the session's console kernel, creating it on first use.
func (m *Manager) sessionRuntime(sessionID, projectID, cwd string) (*Runtime, error) {
	return m.js.Get(sessionID, func() (*Runtime, error) {
		ports := m.portRegistry()
		scripts := m.scriptService()
		sessions, projects, active, abort, start, prompt, queue := m.sessionConfig()
		runtime, err := NewRuntime(ports, scripts, sessions, projects, active, start, abort, prompt, queue, projectID, cwd)
		if err != nil {
			return nil, err
		}
		runtime.sessionID = sessionID
		runtime.boxProvision = m.boxProvisionFn()
		runtime.worktreeLaunch = m.worktreeLaunchFn()
		runtime.work = m.backgroundWork()
		runtime.settled = m.settledFn()
		runtime.deleted = m.deletedFn()
		runtime.servers = m.remoteServers()
		runtime.automations = m.automationStore()
		runtime.savedPrompts = m.savedPromptStore()
		runtime.webhooks = m.webhookStore()
		runtime.webhookBaseURL = m.webhookBaseURLFn()
		runtime.SetCancel(m.Stopped)
		return runtime, nil
	})
}

// dropRuntime forgets a session's kernel: variables and bindings are gone,
// and the next call starts fresh. Safe to call for unknown sessions.
func (m *Manager) dropRuntime(sessionID string) {
	m.js.Drop(sessionID)
}

// SessionRuntimeCount reports how many session kernels are live, for tests
// and status surfaces.
func (m *Manager) SessionRuntimeCount() int {
	return m.js.Len()
}

// Stopped reports whether a stop is in force.
func (m *Manager) Stopped() bool {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.stopped
}
