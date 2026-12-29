// Per-session context-window occupancy: estimated payload tokens against
// the run model's window, cached by message count so the footer ring and
// the on-demand endpoint never pay for a recompute they don't need.
package run

import (
	"context"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/systemprompt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

type contextCacheEntry struct {
	messageCount int
	snapshot     loop.ContextSnapshot
}

type contextCache struct {
	mu      sync.Mutex
	entries map[string]contextCacheEntry
}

// ContextUsage returns the session's cached context snapshot, recomputing
// when the message count moved since the last snapshot. No session (or no
// model window) yields a zero snapshot, never an error for missing rows —
// callers map unknown sessions to 404 themselves.
func (s *Service) ContextUsage(ctx context.Context, sessionID string) (loop.ContextSnapshot, error) {
	return s.contextUsage(ctx, sessionID, nil)
}

// contextUsage measures history, the agent-facing conversation, when the caller
// holds it, and reads the stored one otherwise.
func (s *Service) contextUsage(ctx context.Context, sessionID string, history []any) (loop.ContextSnapshot, error) {
	header, err := s.sessions.Header(sessionID)
	if err != nil {
		return loop.ContextSnapshot{}, err
	}
	if header == nil {
		return loop.ContextSnapshot{}, ErrNoSession
	}

	s.ctxCache.mu.Lock()
	if entry, ok := s.ctxCache.entries[sessionID]; ok && entry.messageCount == header.MessageCount {
		snap := entry.snapshot
		s.ctxCache.mu.Unlock()
		return snap, nil
	}
	s.ctxCache.mu.Unlock()

	model := s.resolveModel(ctx, header.Provider, header.ModelID)
	prompt := s.sessionPrompt(sessionID, systemprompt.BuildOptions{
		Cwd:   header.Cwd,
		Model: header.ModelID,
	})
	if history == nil {
		stored, err := s.LoadHistory(sessionID, withoutImages)
		if err != nil {
			return loop.ContextSnapshot{}, err
		}
		// Materialize so the estimate sees what the provider gets and shares the
		// checkpoint's representation (PreTurn runs on materialized history).
		history = loop.MaterializeHistory(stored)
	}
	// Resolve — not Apply — because a read-only meter must never drop the
	// checkpoint: doing so re-compacted the full history every turn.
	trustFrom := 0
	cp := s.checkpoint(sessionID)
	if compacted, ok := cp.Resolve(history); ok {
		history, trustFrom = compacted, cp.PrefixLen()
	} else {
		history = compaction.Expand(history)
	}
	defs := tools.NewRegistry(tools.DefaultTools()...).Definitions()
	est := compaction.ContextTokens(history, trustFrom, prompt.SystemPrompt, defs)

	snap := loop.ContextSnapshot{
		UsedTokens:     est.Tokens,
		ContextWindow:  model.ContextWindow,
		ThresholdRatio: compaction.ThresholdRatioFor(model.ContextWindow),
		ModelID:        model.ID,
		Provider:       model.Provider,
		Source:         est.Source,
	}
	if model.ContextWindow > 0 {
		snap.PercentUsed = float64(est.Tokens) / float64(model.ContextWindow) * 100
	}

	s.ctxCache.mu.Lock()
	if s.ctxCache.entries == nil {
		s.ctxCache.entries = map[string]contextCacheEntry{}
	}
	s.ctxCache.entries[sessionID] = contextCacheEntry{messageCount: header.MessageCount, snapshot: snap}
	s.ctxCache.mu.Unlock()
	return snap, nil
}

// invalidateContextCache drops the cached snapshot so the next ContextUsage
// call recomputes (used after compaction changes the effective history).
func (s *Service) invalidateContextCache(sessionID string) {
	s.ctxCache.mu.Lock()
	if s.ctxCache.entries != nil {
		delete(s.ctxCache.entries, sessionID)
	}
	s.ctxCache.mu.Unlock()
}

// broadcastContextUsage recomputes (or reuses) the snapshot and pushes it to
// subscribers. history is the run's own conversation, so the chat is not read
// back from storage. Best-effort: a context frame must never fail a turn.
func (s *Service) broadcastContextUsage(ctx context.Context, sessionID string, hub *Hub, history []any) {
	snap, err := s.contextUsage(ctx, sessionID, history)
	if err != nil {
		return
	}
	hub.Broadcast(loop.Event{Kind: loop.EventContextUpdate, Context: &snap})
}
