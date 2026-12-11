package opencode

import (
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
)

// CacheTTL is zero for Responses models on long retention (a 24h server-side
// cache needs no warming); chat-completions models get the usual 5 minutes.
func (p *Provider) CacheTTL(req loop.TurnRequest) time.Duration {
	if IsResponsesModel(req.Model) && req.CacheRetention == loop.CacheLong {
		return 0
	}
	return 5 * time.Minute
}
