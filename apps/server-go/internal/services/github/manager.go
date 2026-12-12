package github

import (
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	pullrequest "github.com/Adelodunpeter25/console/apps/server-go/internal/services/pull_request"
)

const maxRuntimes = 16

type Manager struct {
	mu    sync.Mutex
	js    *jskernel.Cache[*Runtime]
	pulls *pullrequest.Service
}

func NewManager() *Manager {
	return &Manager{js: jskernel.NewCache[*Runtime](maxRuntimes)}
}

func (m *Manager) SetPullRequests(pulls *pullrequest.Service) {
	m.mu.Lock()
	m.pulls = pulls
	m.mu.Unlock()
}

func (m *Manager) pullRequestService() *pullrequest.Service {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.pulls
}

func (m *Manager) sessionRuntime(sessionID, projectID string) (*Runtime, error) {
	return m.js.Get(sessionID, func() (*Runtime, error) {
		pulls := m.pullRequestService()
		runtime, err := NewRuntime(pulls, projectID, sessionID)
		if err != nil {
			return nil, err
		}
		return runtime, nil
	})
}

func (m *Manager) Drop(sessionID string) { m.js.Drop(sessionID) }
