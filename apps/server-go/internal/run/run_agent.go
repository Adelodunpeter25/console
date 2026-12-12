package run

import (
	"context"
	"errors"
	"log/slog"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/stream"
)

type loopStream = stream.Stream[loop.Event]

// runAgentEvents pumps one agent's flat provider stream into the desktop wire
// vocabulary. Terminal metrics are logged once per turn.
func (s *Service) runAgentEvents(ctx context.Context, sessionID, providerID, modelID string, usage *loop.UsageTracker, events *loopStream, hub *Hub) error {
	turner := newTurnTranslator(hub)
	defer func() {
		total := usage.Snapshot().Total()
		slog.Info("run usage", "session", sessionID, "provider", providerID, "model", modelID,
			"turns", total.Turns, "input", total.Input, "cacheRead", total.CacheRead,
			"cacheWrite", total.CacheWrite, "output", total.Output, "coldMisses", total.ColdMisses,
			"missTurns", total.MissTurns, "unreported", total.UnreportedTurns,
			"hitRate", hitRate(total))
		s.recordUsage(sessionID, providerID, modelID, total)
	}()
	for {
		event, err, ok := events.Next()
		if !ok {
			turner.flushTools()
			if err != nil {
				if errors.Is(err, context.Canceled) || ctx.Err() != nil {
					s.broadcastContextUsage(ctx, sessionID, hub)
					return context.Canceled
				}
				hub.Broadcast(loop.Event{Kind: loop.EventError, Text: err.Error()})
				s.notifyEvent(ctx, sessionID, loop.Event{Kind: loop.EventError, Text: err.Error()})
				s.broadcastContextUsage(ctx, sessionID, hub)
				return err
			}
			s.broadcastContextUsage(ctx, sessionID, hub)
			return nil
		}
		if event.Kind == loop.EventUsage {
			s.finalizeCompactionLabel(sessionID, event.Usage)
		}
		turner.translate(event)
		s.notifyEvent(ctx, sessionID, event)
	}
}
