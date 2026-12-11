package codex

import (
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
)

// CacheTTL is OpenAI's default in-memory prompt cache lifetime. The ChatGPT
// backend rejects prompt_cache_retention, so the long tier is unavailable.
func (p *Provider) CacheTTL(req loop.TurnRequest) time.Duration {
	return 5 * time.Minute
}
