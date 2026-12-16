// OpenCode Go model-list cache.
//
// Unlike the OAuth providers, Go's lineup is account-scoped and only known
// from a live discovery call, so the list is fetched lazily and kept for a
// few hours. Setting or clearing the API key invalidates it immediately: the
// previous account's lineup must never survive a credential change.
package opencode

import (
	"context"
	"fmt"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// modelCacheTTL is deliberately long: the Go lineup changes rarely and the
// upstream endpoint is rate-limited. Key changes bypass the TTL entirely.
const modelCacheTTL = 5 * time.Hour

var (
	modelCacheMu sync.Mutex
	modelCacheAt time.Time
	modelCache   []types.Model
	// Last known list, served while a background refresh re-discovers the
	// lineup. Cleared by InvalidateModelCache.
	staleModels []types.Model
	// Single-flight guard for background re-discovery.
	refreshing bool
	// cacheGen bumps on every invalidation; a refresh that started under an
	// older generation discards its result instead of caching a dead key's
	// lineup.
	cacheGen uint64
)

// copyModels duplicates the cache contents, never returning nil — a nil slice
// can serialize as `models: null`, which fails the desktop's catalog decode.
func copyModels(in []types.Model) []types.Model {
	out := make([]types.Model, 0, len(in))
	return append(out, in...)
}

// InvalidateModelCache drops every cached list. Called when the provider's API
// key is set or cleared.
func InvalidateModelCache() {
	modelCacheMu.Lock()
	defer modelCacheMu.Unlock()
	cacheGen++
	modelCacheAt = time.Time{}
	modelCache = nil
	staleModels = nil
	refreshing = false
}

// Snapshot returns the cached list without fetching. Empty (never nil) until
// the first successful discovery.
func Snapshot() []types.Model {
	modelCacheMu.Lock()
	defer modelCacheMu.Unlock()
	return copyModels(modelCache)
}

// CachedModels returns the cached list, refreshing when stale or missing. A
// stale list is served immediately while a background refresh runs; only a
// cold cache blocks. On failure it serves the stale list when present and
// returns the error otherwise.
func CachedModels(ctx context.Context) ([]types.Model, error) {
	modelCacheMu.Lock()
	fresh := len(modelCache) > 0 && time.Since(modelCacheAt) < modelCacheTTL
	stale := copyModels(staleModels)
	busy := refreshing
	modelCacheMu.Unlock()

	if fresh {
		return Snapshot(), nil
	}
	if len(stale) > 0 {
		if !busy {
			go func() {
				defer crashreport.Recover()
				_, _ = refresh(context.Background())
			}()
		}
		return stale, nil
	}
	return refresh(ctx)
}

// refresh fetches the model list with the active key and stores it on success.
// Single-flight: concurrent callers either join the running fetch or read the
// cache.
func refresh(ctx context.Context) ([]types.Model, error) {
	modelCacheMu.Lock()
	if refreshing {
		modelCacheMu.Unlock()
		return Snapshot(), nil
	}
	refreshing = true
	gen := cacheGen
	modelCacheMu.Unlock()
	defer func() {
		modelCacheMu.Lock()
		refreshing = false
		modelCacheMu.Unlock()
	}()

	models, err := FetchModels(ctx, nil, "")
	if err != nil {
		return nil, err
	}
	if len(models) == 0 {
		return nil, fmt.Errorf("OpenCode models response contained no models")
	}

	modelCacheMu.Lock()
	if cacheGen != gen {
		// A credential change happened mid-fetch; this list belongs to the
		// old key. Discard it and let the next read refetch.
		modelCacheMu.Unlock()
		return nil, fmt.Errorf("OpenCode model cache invalidated during refresh")
	}
	modelCache, modelCacheAt = models, time.Now()
	staleModels = models
	out := copyModels(modelCache)
	modelCacheMu.Unlock()
	return out, nil
}
