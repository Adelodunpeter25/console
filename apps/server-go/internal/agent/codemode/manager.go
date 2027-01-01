package codemode

import (
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/mcp"
)

// Manager owns per-session codemode runtimes.
type Manager struct {
	cache *jskernel.Cache[*slot]
	opts  Options
}

// slot is one session's runtime, built on first use. Building happens outside
// the cache's lock, so a cold start in one session does not hold up the others.
type slot struct {
	once sync.Once
	rt   *Runtime
	err  error
}

// maxCodeRuntimes caps live codemode session kernels.
const maxCodeRuntimes = 16

// NewManager returns a manager for session codemode runtimes. The mcp
// manager supplier and mode supplier are installed as mcp.* methods in
// every runtime; the supplier is resolved per call, so a manager attached
// after construction still reaches already-cached runtimes.
func NewManager(mcpManager func() *mcp.Manager, mode func() permissions.Mode) *Manager {
	return &Manager{
		cache: jskernel.NewCache[*slot](maxCodeRuntimes),
		opts:  Options{MCP: mcpManager, Mode: mode},
	}
}

// Get returns the persistent runtime for a session, updating its caller.
func (m *Manager) Get(sessionID string, caller Caller) (*Runtime, error) {
	entry, err := m.cache.Get(sessionID, func() (*slot, error) { return &slot{}, nil })
	if err != nil {
		return nil, err
	}
	entry.once.Do(func() {
		opts := m.opts
		opts.SessionID = sessionID
		entry.rt, entry.err = NewRuntime(caller, opts)
	})
	if entry.err != nil {
		m.cache.Drop(sessionID)
		return nil, entry.err
	}
	entry.rt.SetCaller(caller)
	return entry.rt, nil
}

// Warm builds a session's runtime ahead of its run without touching its caller.
func (m *Manager) Warm(sessionID string) {
	entry, err := m.cache.Get(sessionID, func() (*slot, error) { return &slot{}, nil })
	if err != nil {
		return
	}
	entry.once.Do(func() {
		opts := m.opts
		opts.SessionID = sessionID
		entry.rt, entry.err = NewRuntime(nil, opts)
	})
}

// Drop forgets one session's runtime.
func (m *Manager) Drop(sessionID string) {
	m.cache.Drop(sessionID)
}
