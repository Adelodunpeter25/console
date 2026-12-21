package integrations

import (
	"context"
	"fmt"
	"io"
	"net/http"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/MoeForge/moego/json"
)

// Update checks for the updatable integrations (gh, Agent Browser). The
// integrations list is read live on every request, so latest-version checks
// are cached in memory and refreshed at most once per check interval — and
// only in the background, never blocking the list. A failed check keeps the
// last known answer: an offline server must not make every row look broken.
// latest_version/update_available stay absent until a check has succeeded.

var updateCheckInterval = 12 * time.Hour

// npmRegistryBase is a var so tests can point it at an httptest server.
var npmRegistryBase = "https://registry.npmjs.org"

type latestVersionCache struct {
	mu      sync.Mutex
	values  map[string]string // integration id -> latest version (no leading v)
	fetched map[string]time.Time
	running map[string]bool
}

var latestCache = &latestVersionCache{
	values:  map[string]string{},
	fetched: map[string]time.Time{},
	running: map[string]bool{},
}

// applyLatestVersion decorates an installed row with its cached latest
// version and kicks a background refresh when the cache is stale. Called by
// CheckGhCLI/CheckAgentBrowser so every read path (list, install, update)
// agrees on what "latest" means.
func applyLatestVersion(info *IntegrationInfo, fetch func(context.Context) (string, error)) {
	if !info.Installed || info.Version == "" {
		return
	}
	latestCache.mu.Lock()
	latest, ok := latestCache.values[info.ID]
	stale := true
	if at, seen := latestCache.fetched[info.ID]; seen && time.Since(at) < updateCheckInterval {
		stale = false
	}
	running := latestCache.running[info.ID]
	if stale && !running {
		latestCache.running[info.ID] = true
		go refreshLatestVersion(info.ID, fetch)
	}
	latestCache.mu.Unlock()
	if ok && latest != "" {
		info.LatestVersion = latest
		info.UpdateAvailable = versionGreater(latest, info.Version)
	}
}

func refreshLatestVersion(id string, fetch func(context.Context) (string, error)) {
	latest, err := fetch(context.Background())
	latestCache.mu.Lock()
	defer latestCache.mu.Unlock()
	delete(latestCache.running, id)
	if err != nil || latest == "" {
		return // keep the last known answer; retry on the next read past the interval
	}
	latestCache.values[id] = latest
	latestCache.fetched[id] = time.Now()
}

// versionGreater reports whether a is a newer version than b. Handles the
// dotted-numeric versions these tools publish (2.75.0, 0.45.1); anything else
// falls back to plain string inequality (never equal versions).
func versionGreater(a, b string) bool {
	a = strings.TrimPrefix(strings.TrimSpace(a), "v")
	b = strings.TrimPrefix(strings.TrimSpace(b), "v")
	if a == b {
		return false
	}
	pa, pb := strings.Split(a, "."), strings.Split(b, ".")
	for i := 0; i < len(pa) || i < len(pb); i++ {
		var na, nb int
		if i < len(pa) {
			na, _ = strconv.Atoi(pa[i])
		}
		if i < len(pb) {
			nb, _ = strconv.Atoi(pb[i])
		}
		if na != nb {
			return na > nb
		}
	}
	return false
}

func ghLatestVersion(ctx context.Context) (string, error) {
	tag, err := ghLatestTag(ctx)
	if err != nil {
		return "", err
	}
	return strings.TrimPrefix(tag, "v"), nil
}

func agentBrowserLatestVersion(ctx context.Context) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, npmRegistryBase+"/agent-browser/latest", nil)
	if err != nil {
		return "", err
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("User-Agent", "console-agent")
	resp, err := (&http.Client{Timeout: 30 * time.Second}).Do(req)
	if err != nil {
		return "", fmt.Errorf("could not reach the npm registry to check for Agent Browser updates: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("could not check for Agent Browser updates (registry answered %d)", resp.StatusCode)
	}
	var parsed struct {
		Version string `json:"version"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 1<<20)).Decode(&parsed); err != nil {
		return "", fmt.Errorf("could not read the Agent Browser version from the registry: %w", err)
	}
	v := strings.TrimSpace(parsed.Version)
	if v == "" {
		return "", fmt.Errorf("the npm registry did not return an Agent Browser version")
	}
	return v, nil
}
