package run

import (
	"context"
	"errors"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/systemprompt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

var (
	ErrNothingToCompact = errors.New("nothing to compact")
	ErrCompacting       = errors.New("session is already compacting")
)

// minTokensSinceCompaction is how much must have been added since the last
// compaction before another one is worth a marker in the chat.
var minTokensSinceCompaction = 2000

// compacting holds the cancel func of each session's manual compaction.
var compacting sync.Map

// Compact compacts a session's history on request. It refuses while a run is
// active, since the run owns the history and its cached prefix.
func (s *Service) Compact(ctx context.Context, sessionID string) error {
	// The summary is a model call that a dropped client must not abort halfway.
	// A run that starts meanwhile does cancel it, since the run owns the history.
	ctx, cancel := context.WithCancel(context.WithoutCancel(ctx))
	defer cancel()
	if _, busy := compacting.LoadOrStore(sessionID, cancel); busy {
		return ErrCompacting
	}
	defer compacting.Delete(sessionID)
	if err := s.moveLock(sessionID); err != nil {
		return err
	}
	if s.IsActive(sessionID) {
		return ErrActive
	}
	header, err := s.sessions.Header(sessionID)
	if err != nil {
		return err
	}
	if header == nil {
		return ErrNoSession
	}
	model := s.resolveModel(ctx, header.Provider, header.ModelID)
	prompt := s.sessionPrompt(sessionID, systemprompt.BuildOptions{Cwd: header.Cwd, Model: header.ModelID})
	history, err := s.LoadHistory(sessionID, withImages)
	if err != nil {
		return err
	}
	history = loop.MaterializeHistory(history)
	checkpoint := s.checkpoint(sessionID)
	working, reused := checkpoint.Apply(history)
	trustFrom := 0
	if reused {
		trustFrom = checkpoint.PrefixLen()
	} else {
		working = compaction.Expand(history)
	}
	defs := tools.NewRegistry(tools.DefaultTools()...).Definitions()
	if reused && compaction.EstimatePayloadTokens(working[trustFrom:], "", nil).Tokens < minTokensSinceCompaction {
		return ErrNothingToCompact
	}
	_, ok := s.compactHistory(ctx, sessionID, model, prompt.SystemPrompt, defs, &accountPins{}, s.Hub(sessionID), history, working, checkpoint, reused, trustFrom, compactionOptions(model.ContextWindow))
	if !ok {
		if ctx.Err() != nil {
			return ErrActive
		}
		return ErrNothingToCompact
	}
	return nil
}
