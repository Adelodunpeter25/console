package run

import (
	"context"
	"fmt"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// parseModelRef finds a #model-id reference in a prompt. IDs are ASCII letters,
// digits, dots, dashes and underscores, and must contain a letter; that covers
// every catalog id while leaving prose like #1 or IP addresses untouched.
func parseModelRef(text string) string {
	for _, field := range strings.Fields(text) {
		if !strings.HasPrefix(field, "#") || len(field) == 1 {
			continue
		}
		id := strings.Trim(field[1:], ".,:;!?)")
		if id == "" || !validModelRef(id) {
			continue
		}
		return id
	}
	return ""
}

func validModelRef(id string) bool {
	hasLetter := false
	for _, r := range id {
		if r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' {
			hasLetter = true
			continue
		}
		if r >= '0' && r <= '9' || r == '-' || r == '_' || r == '.' {
			continue
		}
		return false
	}
	return hasLetter
}

// resolveModelRef finds a model by exact (case-insensitive) id across every
// configured provider. Live-discovery providers can carry models absent from
// the static catalog, so those are queried when the snapshot misses. A ref
// matching more than one provider is ambiguous and is not injected.
func resolveModelRef(ctx context.Context, ref string) (provider string, model types.Model, found bool, ambiguous bool) {
	var matches []types.Model
	seen := make(map[string]bool)
	for _, entry := range providers.ListProvidersWithContext(ctx) {
		for _, m := range entry.Models {
			if !strings.EqualFold(m.ID, ref) {
				continue
			}
			key := entry.Name + ":" + m.ID
			if seen[key] {
				continue
			}
			seen[key] = true
			m.Provider = entry.Name
			matches = append(matches, m)
		}
	}
	if len(matches) == 0 {
		// Live providers whose static snapshot is empty (OpenCode) or stale.
		for _, entry := range providers.ListProviders() {
			m, ok := providers.ResolveLiveModel(ctx, entry.Name, ref)
			if !ok {
				continue
			}
			key := entry.Name + ":" + m.ID
			if seen[key] {
				continue
			}
			seen[key] = true
			m.Provider = entry.Name
			matches = append(matches, m)
		}
	}
	switch len(matches) {
	case 0:
		return "", types.Model{}, false, false
	case 1:
		return matches[0].Provider, matches[0], true, false
	default:
		return "", types.Model{}, false, true
	}
}

// pinnedModelProvider returns the provider a model chip pinned for ref, from
// a contextFiles entry like "model:codex:gpt-6-luna". The picker knows the
// provider and stores it there; the prompt text is only the bare "#id".
func pinnedModelProvider(contextFiles []string, ref string) (string, bool) {
	for _, cf := range contextFiles {
		rest, ok := strings.CutPrefix(cf, "model:")
		if !ok {
			continue
		}
		provider, id, pinned := strings.Cut(rest, ":")
		if !pinned || provider == "" {
			continue
		}
		if strings.EqualFold(id, ref) {
			return provider, true
		}
	}
	return "", false
}

// resolveModelRefInProvider finds ref only within provider: the catalog
// snapshot first, then that provider's live discovery. A pinned chip is
// authoritative, so a miss here does not fall back to another provider.
func resolveModelRefInProvider(ctx context.Context, provider, ref string) (types.Model, bool) {
	for _, entry := range providers.ListProvidersWithContext(ctx) {
		if !strings.EqualFold(entry.Name, provider) {
			continue
		}
		for _, m := range entry.Models {
			if strings.EqualFold(m.ID, ref) {
				m.Provider = entry.Name
				return m, true
			}
		}
		if m, ok := providers.ResolveLiveModel(ctx, entry.Name, ref); ok {
			m.Provider = entry.Name
			return m, true
		}
		return types.Model{}, false
	}
	return types.Model{}, false
}

// modelRefHint is the per-turn note that gives the agent exact values to pass
// to console.session.create. It rides in TurnContext, so it is never persisted
// and never invalidates the cached prefix. A model chip's pinned provider in
// contextFiles wins; only a bare "#id" typed as text resolves across every
// provider.
func modelRefHint(ctx context.Context, text string, contextFiles []string) string {
	ref := parseModelRef(text)
	if ref == "" {
		return ""
	}
	if pinned, ok := pinnedModelProvider(contextFiles, ref); ok {
		if model, found := resolveModelRefInProvider(ctx, pinned, ref); found {
			return fmt.Sprintf("[Model reference: #%s -> provider=%q, model=%q]", ref, model.Provider, model.ID)
		}
		return fmt.Sprintf("[Model reference: #%s could not be resolved for provider %q; call console.models() for valid model ids]", ref, pinned)
	}
	provider, model, found, ambiguous := resolveModelRef(ctx, ref)
	if ambiguous {
		return fmt.Sprintf("[Model reference: #%s is ambiguous across providers; ask which provider to use]", ref)
	}
	if !found {
		return fmt.Sprintf("[Model reference: #%s could not be resolved; call console.models() for valid model ids]", ref)
	}
	return fmt.Sprintf("[Model reference: #%s -> provider=%q, model=%q]", ref, provider, model.ID)
}
