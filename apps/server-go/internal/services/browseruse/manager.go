// Manager owns one browser kernel per chat session: a persistent JavaScript
// runtime with a preinstalled `browser` object, plus the set of tabs that
// kernel opened. The kernel is what /browser-use activates; it lets one
// bounded call navigate, wait, extract and clean up instead of one low-level
// `browser` action per step. The API is documented in SKILL.md.
package browseruse

import (
	"context"
	"errors"
	"log/slog"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

// maxJSRuntimes caps live session kernels, like CUA. Eviction drops variables
// only: the owned-tab set lives here, so a later reset still closes what an
// evicted kernel opened.
const maxJSRuntimes = 16

// maxOwnedTabs caps the tabs one kernel may own at once. A research workflow
// needs a handful; more than that is usually a leak the reset should clean.
const maxOwnedTabs = 5

// Manager hands out per-session runtimes and tracks kernel-owned tabs.
type Manager struct {
	mu sync.Mutex
	js *jskernel.Cache[*JSRuntime]
	// owned maps a session to the tab ids its kernel opened (browser.open).
	// Closed or reset tabs are removed; the set survives runtime eviction.
	owned map[string]map[string]bool
}

// NewManager returns a manager with no runtimes and no owned tabs.
func NewManager() *Manager {
	return &Manager{js: jskernel.NewCache[*JSRuntime](maxJSRuntimes), owned: map[string]map[string]bool{}}
}

// runtime returns the session's kernel, creating it on first use. The handler
// is the run's bridge to the server browser; a runtime restored by a later
// run rebinds to that run's handler, so actions always ride the live
// connection.
func (m *Manager) runtime(sessionID string, handler tools.BrowserHandler) (*JSRuntime, error) {
	rt, err := m.js.Get(sessionID, func() (*JSRuntime, error) {
		return NewJSRuntime(m, sessionID, handler)
	})
	if err != nil {
		return nil, err
	}
	rt.setHandler(handler)
	return rt, nil
}

// dropRuntime forgets a session's kernel: variables are gone and the next
// call starts fresh. Owned tabs are kept so reset can still close them.
func (m *Manager) dropRuntime(sessionID string) {
	m.js.Drop(sessionID)
}

// ownTab records a tab as kernel-owned for the session, enforcing the cap.
func (m *Manager) ownTab(sessionID, tabID string) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	set, ok := m.owned[sessionID]
	if !ok {
		set = map[string]bool{}
		m.owned[sessionID] = set
	}
	if set[tabID] {
		return nil
	}
	if len(set) >= maxOwnedTabs {
		return &jskernel.Error{Msg: errOwnedTabCap}
	}
	set[tabID] = true
	return nil
}

// adoptTab records a tab as owned without the cap, for tabs a page opened.
func (m *Manager) adoptTab(sessionID, tabID string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.owned[sessionID] == nil {
		m.owned[sessionID] = map[string]bool{}
	}
	m.owned[sessionID][tabID] = true
}

// isOwned reports whether the session's kernel owns the tab.
func (m *Manager) isOwned(sessionID, tabID string) bool {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.owned[sessionID][tabID]
}

// forgetTab removes a tab from the owned set (after close or targeted reset).
func (m *Manager) forgetTab(sessionID, tabID string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if set, ok := m.owned[sessionID]; ok {
		delete(set, tabID)
		if len(set) == 0 {
			delete(m.owned, sessionID)
		}
	}
}

// ownedTabs lists the session's kernel-owned tab ids.
func (m *Manager) ownedTabs(sessionID string) []string {
	m.mu.Lock()
	defer m.mu.Unlock()
	out := make([]string, 0, len(m.owned[sessionID]))
	for id := range m.owned[sessionID] {
		out = append(out, id)
	}
	return out
}

// DropSession forgets a chat's kernel and owned-tab set. The caller closes
// the tabs themselves: this only drops the server-side state, so a deleted or
// settled chat cannot leave a runtime or ownership entries behind.
func (m *Manager) DropSession(sessionID string) {
	m.dropRuntime(sessionID)
	m.mu.Lock()
	delete(m.owned, sessionID)
	m.mu.Unlock()
}

// closeTabViaHandler closes one owned tab through a browser handler. The
// low-level handler reports failures in the result's Error field with a nil
// Go error, so both must be checked — checking only err silently forgets
// tabs whose close actually failed.
func closeTabViaHandler(ctx context.Context, handler tools.BrowserHandler, sessionID, tabID, why string) bool {
	res, err := handler(ctx, tools.BrowserActionRequest{Action: "close_tab", TabID: tabID})
	if err != nil {
		slog.Warn("browseruse: close owned tab failed", "session", sessionID, "tab", tabID, "why", why, "error", err)
		return false
	}
	if res.Error != "" {
		slog.Warn("browseruse: close owned tab failed", "session", sessionID, "tab", tabID, "why", why, "error", res.Error)
		return false
	}
	return true
}

// CloseOwnedTabs closes every tab this session's kernel opened and clears the
// kernel's references to them, without dropping the runtime: variables
// survive, but handles and the active-tab pointer to closed pages do not.
// Used when a chat settles — tabs persist between runs, so settle is the
// lifecycle end for the tabs a session leaves open. Failed closes stay owned
// so a later cleanup can retry.
func (m *Manager) CloseOwnedTabs(ctx context.Context, sessionID string, handler tools.BrowserHandler, why string) {
	if handler == nil {
		return
	}
	closed := map[string]bool{}
	for _, id := range m.ownedTabs(sessionID) {
		if !closeTabViaHandler(ctx, handler, sessionID, id, why) {
			continue
		}
		m.forgetTab(sessionID, id)
		closed[id] = true
	}
	if len(closed) > 0 {
		if rt, err := m.js.Get(sessionID, func() (*JSRuntime, error) { return nil, errors.New("no runtime") }); err == nil && rt != nil {
			rt.dropClosedTabs(closed)
		}
	}
}
