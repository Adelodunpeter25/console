package run

import (
	"context"
	"errors"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/systemprompt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

var ErrNothingToCompact = errors.New("nothing to compact")

// Compact compacts a session's history on request. It refuses while a run is
// active, since the run owns the history and its cached prefix.
func (s *Service) Compact(ctx context.Context, sessionID string) error {
	// The summary is a model call that a dropped client must not abort halfway.
	ctx = context.WithoutCancel(ctx)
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
	history, err := s.LoadHistory(sessionID)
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
		working = history
	}
	defs := tools.NewRegistry(tools.DefaultTools()...).Definitions()
	_, ok := s.compactHistory(ctx, sessionID, model, prompt.SystemPrompt, defs, &accountPins{}, s.Hub(sessionID), history, working, checkpoint, reused, trustFrom, compaction.Options{})
	if !ok {
		return ErrNothingToCompact
	}
	return nil
}
