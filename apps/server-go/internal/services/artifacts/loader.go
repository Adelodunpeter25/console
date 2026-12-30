package artifacts

import (
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// Loader brings the artifact tools and preview into a run when /artifacts is
// active.
type Loader struct {
	opts    Options
	browser tools.BrowserHandler
	mu      sync.Mutex
	loaded  bool
}

// NewLoader returns a loader bound to one session's workspace and browser bridge.
func NewLoader(opts Options, browser tools.BrowserHandler) *Loader {
	return &Loader{opts: opts, browser: browser}
}

// Loaded reports whether the tools have been brought into some run.
func (l *Loader) Loaded() bool {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.loaded
}

// Load appends the artifact tools and preview to registry and marks the group loaded.
func (l *Loader) Load(registry *tools.Registry) (int, error) {
	registry.Add(NewCreateArtifactTool(l.opts.ArtifactsDir, l.opts.SessionID), NewUpdateArtifactTool(l.opts.ArtifactsDir, l.opts.SessionID, l.opts.Sharer), NewReadArtifactTool(l.opts.ArtifactsDir), NewListArtifactTool(l.opts.ArtifactsDir, l.opts.SessionID))
	registry.Add(NewDeleteArtifactTool(l.opts.ArtifactsDir, l.opts.Sharer))
	if l.opts.Sharer != nil {
		registry.Add(NewShareArtifactTool(l.opts.ArtifactsDir, l.opts.Sharer), NewUnshareArtifactTool(l.opts.ArtifactsDir, l.opts.Sharer))
	}
	registry.Add(NewPreviewTool(l.opts, l.browser))
	l.mu.Lock()
	l.loaded = true
	l.mu.Unlock()
	count := 6
	if l.opts.Sharer != nil {
		count = 8
	}
	return count, nil
}
