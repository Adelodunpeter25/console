package claude

import (
	"context"
	"io"
	"strings"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
)

// CountTokens implements loop.TokenCounter via Anthropic's count_tokens
// endpoint. It counts the exact system prompt, tools and messages of a
// TurnRequest without generating, so compaction and the Context meter can
// report a real prompt size instead of a character estimate.
func (p *Provider) CountTokens(ctx context.Context, req loop.TurnRequest) (int, bool) {
	cred, err := p.loadCredential(req.AccountID)
	if err != nil {
		return 0, false
	}
	body := BuildRequestBody(req.Model, req.SystemPrompt, req.Messages, req.Tools, req.CacheRetention, req.ThinkingLevel)
	AppendTail(body, req.Tail)
	delete(body, "max_tokens")
	delete(body, "thinking")
	delete(body, "stream")
	resp, err := p.doRequest(ctx, CountTokensURL(p.baseURL()), cred.AccessToken, req.ConversationID, body)
	if err != nil {
		return 0, false
	}
	defer resp.Body.Close()
	var out struct {
		InputTokens int `json:"input_tokens"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 64<<10)).Decode(&out); err != nil || out.InputTokens <= 0 {
		return 0, false
	}
	return out.InputTokens, true
}

func CountTokensURL(baseURL string) string {
	if baseURL == "" {
		baseURL = BaseURL()
	}
	return strings.TrimRight(baseURL, "/") + "/v1/messages/count_tokens?beta=true"
}
