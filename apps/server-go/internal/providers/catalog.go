// Provider + model catalog: static seeds, provider listing, and dynamic
// model refresh with favorites-first sorting. Only implemented providers are listed.
package providers

import (
	"context"
	"sort"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/antigravity"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/claude"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/codex"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/devin"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/opencode"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// catalogWait is how long the provider list waits for model discovery. A slower
// one keeps running and fills its cache for the next read.
const catalogWait = 5 * time.Second

// ListProvidersWithContext returns catalog entries for implemented providers,
// refreshing model snapshots from live discovery when logged in. Providers are
// asked side by side, and one that does not answer in time is listed with the
// models already known.
func ListProvidersWithContext(ctx context.Context) []types.ProviderEntry {
	entries := ListProviders()
	type found struct {
		index  int
		models []types.Model
	}
	results := make(chan found, len(entries))
	waiting := 0
	// Discovery may outlive this request, so it must not hold its context.
	background := context.WithoutCancel(ctx)
	discover := func(i int, models func(context.Context) []types.Model) {
		waiting++
		go func() {
			defer crashreport.Recover()
			results <- found{i, models(background)}
		}()
	}
	for i := range entries {
		switch entries[i].Name {
		case "antigravity":
			if entries[i].Connected = antigravity.CredentialExists(); entries[i].Connected {
				discover(i, antigravity.CachedModels)
			}
		case "codex":
			if entries[i].Connected = codex.CredentialExists(); entries[i].Connected {
				discover(i, codex.CachedModels)
			}
		case "claude":
			if entries[i].Connected = claude.CredentialExists(); entries[i].Connected {
				discover(i, claude.CachedModels)
			}
		case "devin":
			if entries[i].Connected = devin.CredentialExists(); entries[i].Connected {
				discover(i, devin.CachedModels)
			}
		case "opencode":
			// Go's lineup is account-scoped and only known from discovery.
			_, err := opencode.APIKey()
			entries[i].Connected = err == nil
			discover(i, OpenCodeCachedModels)
		}
	}
	deadline := time.After(catalogWait)
	for ; waiting > 0; waiting-- {
		select {
		case r := <-results:
			entries[r.index].Models = r.models
		case <-deadline:
			return entries
		}
	}
	return entries
}

// WarmModels fills the model caches of the providers that have a credential,
// in the background, so the first turn resolves its model without a fetch.
func WarmModels() {
	warm := func(fetch func(context.Context)) {
		go func() {
			defer crashreport.Recover()
			ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
			defer cancel()
			fetch(ctx)
		}()
	}
	if antigravity.CredentialExists() {
		warm(func(ctx context.Context) { antigravity.CachedModels(ctx) })
	}
	if claude.CredentialExists() {
		warm(func(ctx context.Context) { claude.CachedModels(ctx) })
	}
	if codex.CredentialExists() {
		warm(func(ctx context.Context) { codex.CachedModels(ctx) })
	}
	if devin.CredentialExists() {
		warm(func(ctx context.Context) { devin.CachedModels(ctx) })
	}
	if _, err := opencode.APIKey(); err == nil {
		warm(func(ctx context.Context) { _, _ = opencode.CachedModels(ctx) })
		warm(func(ctx context.Context) { opencode.EnsureMetadata(ctx, nil) })
	}
}

// ListProviders returns catalog entries for implemented providers.
func ListProviders() []types.ProviderEntry {
	return []types.ProviderEntry{
		{
			Name: "antigravity", DisplayName: "Google Antigravity",
			Description: "Daily Cloud Code Assist endpoint with Antigravity session envelope",
			Models:      antigravity.Snapshot(), AuthMethod: "oauth",
		},
		{
			Name: "codex", DisplayName: "Codex",
			Description: "ChatGPT subscription models through the Codex Responses API",
			Models:      codex.Snapshot(), AuthMethod: "oauth",
		},
		{
			Name: "claude", DisplayName: "Claude",
			Description: "Anthropic subscription models through the Messages API",
			Models:      claude.Snapshot(), AuthMethod: "oauth",
		},
		{
			Name: "devin", DisplayName: "Devin",
			Description: "Cognition Devin subscription models through the Cascade Connect-RPC API",
			Models:      devin.Snapshot(), AuthMethod: "oauth",
		},
		{
			Name: "opencode", DisplayName: "OpenCode Go",
			Description: "Subscription models through the OpenCode Go API",
			// "api-key", not "none": both clients hide providers whose
			// auth_method is "none", which would make the field unreachable.
			//
			// Models is deliberately empty. Go's lineup is account-scoped and
			// changes often, so a static list here would drift immediately; the
			// pickers read /api/providers/opencode/models instead, and
			// ResolveLiveModel covers individual lookups. Note the key is now
			// required rather than optional — Go has no anonymous tier.
			Models: nil, AuthMethod: "api-key",
		},
	}
}

// SupportsAPIKey reports whether a catalog provider accepts a pasted key, and
// so may be targeted by PUT/DELETE /api/providers/:id/credential.
//
// Derived from the catalog rather than a hand-kept list, so a provider cannot
// be added in one place and forgotten in the other.
func SupportsAPIKey(provider string) bool {
	for _, entry := range ListProviders() {
		if entry.Name == provider && entry.AuthMethod == AuthMethodAPIKey {
			return true
		}
	}
	return false
}

// AuthMethodAPIKey marks a provider whose credential is a key the owner pastes
// once, rather than an OAuth session this server renews on its own.
const AuthMethodAPIKey = "api-key"

// AntigravityModels returns live Antigravity models from the hourly
// discovery cache, or nil when logged out / undiscovered. There is no
// static seed: the endpoint is the only source of truth.
func AntigravityModels(ctx context.Context) []types.Model {
	return antigravity.CachedModels(ctx)
}

// CodexModels returns live Codex models from the hourly discovery cache,
// or empty when logged out / undiscovered. There is no static seed: the
// endpoint is the only source of truth.
func CodexModels(ctx context.Context) []types.Model {
	return codex.CachedModels(ctx)
}

// ClaudeModels returns live Claude models from the hourly discovery cache,
// or empty when logged out / undiscovered. There is no static seed: the
// endpoint is the only source of truth.
func ClaudeModels(ctx context.Context) []types.Model {
	return claude.CachedModels(ctx)
}

// OpenCodeModels returns the live Go model list.
//
// Unlike the other providers there is no offline fallback: the previous one was
// a hardcoded free-tier model, and since Go has no free tier a fallback could
// only be a lie. An unconfigured or unreachable provider now surfaces its own
// error instead of quietly advertising a model that cannot be called.
func OpenCodeModels(ctx context.Context) ([]types.Model, error) {
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	return opencode.CachedModels(ctx)
}

// OpenCodeCachedModels is OpenCodeModels for the provider catalog, where a
// discovery failure must not fail the whole /api/providers call. Empty when
// no key is configured or the fetch fails with nothing cached.
func OpenCodeCachedModels(ctx context.Context) []types.Model {
	models, _ := OpenCodeModels(ctx)
	return models
}

// InvalidateOpenCodeModels drops the OpenCode model cache after a credential
// change, so the next catalog or models read refetches for the new key.
func InvalidateOpenCodeModels() {
	opencode.InvalidateModelCache()
}

// SortModelsByFavorites moves favorited models first (stable).
func SortModelsByFavorites(models []types.Model, favs []types.ModelFavorite) []types.Model {
	if len(favs) == 0 {
		return models
	}
	favSet := make(map[string]bool, len(favs))
	for _, f := range favs {
		favSet[f.Provider+":"+f.ModelID] = true
	}
	out := append([]types.Model(nil), models...)
	sort.SliceStable(out, func(i, j int) bool {
		aFav := favSet[out[i].Provider+":"+out[i].ID]
		bFav := favSet[out[j].Provider+":"+out[j].ID]
		return aFav && !bFav
	})
	return out
}

// FindModel looks up a model by provider and id (case-insensitive),
// mirroring findModelInProvider. For antigravity this covers the
// live-discovery snapshot served via ListProviders (no fetch — callers
// needing a cold lookup use antigravity.ResolveModel with a context).
func FindModel(providerID, modelID string) (types.Model, bool) {
	for _, entry := range ListProviders() {
		if entry.Name != providerID {
			continue
		}
		for _, m := range entry.Models {
			if strings.EqualFold(m.ID, modelID) {
				return m, true
			}
		}
	}
	return types.Model{}, false
}

// ResolveLiveModel finds id in a provider's live-discovery cache, fetching
// once on a cold cache. Used by run resolution so the compaction threshold
// and context math track real windows instead of the 128k synthetic
// fallback. Providers without live discovery miss.
func ResolveLiveModel(ctx context.Context, providerID, modelID string) (types.Model, bool) {
	switch providerID {
	case "antigravity":
		return antigravity.ResolveModel(ctx, modelID)
	case "claude":
		return claude.ResolveModel(ctx, modelID)
	case "codex":
		return codex.ResolveModel(ctx, modelID)
	case "devin":
		return devin.ResolveModel(ctx, modelID)
	case "opencode":
		// Without this, any Go model not in the (now empty) static catalog
		// would fall through to the 128k synthetic entry in
		// run.resolveModel — understating a 1M window by 8x and offering no
		// effort levels.
		return opencode.ResolveModel(ctx, modelID)
	default:
		return types.Model{}, false
	}
}

// IsCatalogProvider reports whether id is a known catalog provider id
// (implemented or not).
func IsCatalogProvider(id string) bool {
	switch id {
	case "antigravity", "codex", "claude", "devin", "opencode":
		return true
	default:
		return false
	}
}
