package run

import (
	"log/slog"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/usagestats"
)

// SetUsageStats attaches the store that persists per-run token usage for the
// usage page (nil-safe: without it runs are simply not recorded).
func (s *Service) SetUsageStats(store *usagestats.Service) {
	s.mu.Lock()
	s.usageStats = store
	s.mu.Unlock()
}

func (s *Service) recordUsage(sessionID, providerID, modelID string, total loop.RunUsage) {
	s.mu.Lock()
	store := s.usageStats
	s.mu.Unlock()
	if store == nil || total.Turns == 0 {
		return
	}
	err := store.Record(usagestats.Run{
		SessionID: sessionID, Provider: providerID, Model: modelID, Turns: total.Turns,
		Input: total.Input, CacheRead: total.CacheRead, CacheWrite: total.CacheWrite,
		Output: total.Output, ColdMisses: total.ColdMisses, MissTurns: total.MissTurns,
	})
	if err != nil {
		slog.Warn("record usage failed", "error", err)
	}
}
