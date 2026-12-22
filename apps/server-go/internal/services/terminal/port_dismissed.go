package terminal

import (
	"log/slog"
	"maps"
	"os"
	"slices"

	"github.com/MoeForge/moego/json"
)

// LoadDismissed reads the ports the user removed and keeps later removals in
// the same file, so a restart does not forward them again.
func (r *PortRegistry) LoadDismissed(path string) {
	var ports []int
	raw, err := os.ReadFile(path)
	if err == nil {
		err = json.Unmarshal(raw, &ports)
	}
	if err != nil && !os.IsNotExist(err) {
		slog.Warn("could not read the removed ports", "error", err)
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	r.dismissedPath = path
	for _, port := range ports {
		r.dismissed[port] = true
	}
}

// setDismissed records whether the user wants port left alone.
func (r *PortRegistry) setDismissed(port int, dismissed bool) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.dismissed[port] == dismissed {
		return
	}
	if dismissed {
		r.dismissed[port] = true
	} else {
		delete(r.dismissed, port)
	}
	if r.dismissedPath == "" {
		return
	}
	raw, err := json.Marshal(slices.Sorted(maps.Keys(r.dismissed)))
	if err == nil {
		err = os.WriteFile(r.dismissedPath, raw, 0o600)
	}
	if err != nil {
		slog.Warn("could not save the removed ports", "error", err)
	}
}
