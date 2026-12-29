// Package simuse is the agent-facing `sim` capability: a JavaScript kernel
// over the sim-go SDK that observes and drives iOS simulators and Android
// emulators. It shares the device service's SDK client, so the user's live
// view and the agent see the same devices.
package simuse

import (
	"sync"

	"github.com/Adelodunpeter25/sim-go/sdk"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/device"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

var maxRuntimes = 16

type Manager struct {
	mu      sync.Mutex
	js      *jskernel.Cache[*Runtime]
	devices *device.Service
	locks   map[string]*sync.Mutex
	work    func() *background.Manager
	booting map[string]*bootOp
}

func NewManager() *Manager {
	return &Manager{js: jskernel.NewCache[*Runtime](maxRuntimes), locks: map[string]*sync.Mutex{}, booting: map[string]*bootOp{}}
}

func (m *Manager) SetDevices(d *device.Service) {
	m.mu.Lock()
	m.devices = d
	m.mu.Unlock()
}

// SetBackgroundWork attaches the background-work manager that announces a
// boot finishing after the foreground wait gave up.
func (m *Manager) SetBackgroundWork(work func() *background.Manager) {
	m.mu.Lock()
	m.work = work
	m.mu.Unlock()
}

func (m *Manager) backgroundWork() *background.Manager {
	m.mu.Lock()
	work := m.work
	m.mu.Unlock()
	if work == nil {
		return nil
	}
	return work()
}

func (m *Manager) deviceService() *device.Service {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.devices
}

func (m *Manager) client() *sdk.Client {
	if d := m.deviceService(); d != nil {
		return d.Client()
	}
	return nil
}

// lock serializes agent actions on one device so two sessions cannot
// interleave taps; the returned func releases it.
func (m *Manager) lock(key string) func() {
	m.mu.Lock()
	l, ok := m.locks[key]
	if !ok {
		l = &sync.Mutex{}
		m.locks[key] = l
	}
	m.mu.Unlock()
	l.Lock()
	return l.Unlock
}

func (m *Manager) sessionRuntime(sessionID string) (*Runtime, error) {
	return m.js.Get(sessionID, func() (*Runtime, error) { return NewRuntime(m, sessionID) })
}

// guestRuntime is the runtime of a chat that lives on another server.
func (m *Manager) guestRuntime(chat string) (*Runtime, error) {
	return m.js.Get(chat, func() (*Runtime, error) { return NewRuntime(m, "") })
}

func (m *Manager) Drop(sessionID string) { m.js.Drop(sessionID) }
