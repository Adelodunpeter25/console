// Claude Messages streaming provider: request body, Anthropic SSE
// parsing, tool_use reassembly, usage normalization. Implements
// loop.Provider so the agent loop drives turns without changes.
package claude

import (
	"bufio"
	"bytes"
	"context"
	"fmt"
	"github.com/MoeForge/moego/json"
	"io"
	"net/http"
	"runtime"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/accounts"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/stream"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/shared"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/slowpath"
)

// Provider streams Claude Messages turns. HTTPClient and BaseURL are
// overridable for tests; CredentialLoader defaults to OAuth file/env.
type Provider struct {
	BaseURL          string
	HTTPClient       *http.Client
	CredentialLoader func() (ParsedCredential, error)
}

func (p *Provider) baseURL() string {
	if p.BaseURL != "" {
		return p.BaseURL
	}
	return BaseURL()
}

func (p *Provider) httpClient() *http.Client {
	if p.HTTPClient != nil {
		return p.HTTPClient
	}
	return shared.StreamClient
}

func (p *Provider) loadCredential(accountID string) (ParsedCredential, error) {
	if p.CredentialLoader != nil {
		return p.CredentialLoader()
	}
	// A pinned account loads its own file and refreshes into it (decision
	// 7): switching the active account mid-run must not change what this
	// run authenticates as, and a deleted pin fails loudly instead of
	// falling back to another account.
	if accountID != "" {
		cred, err := LoadCredentialFor(accountID)
		if err != nil {
			return ParsedCredential{}, accounts.PinnedError("claude", accountID, err)
		}
		return RefreshFor(accountID, nil, cred)
	}
	cred, err := LoadCredential()
	if err != nil {
		return ParsedCredential{}, err
	}
	return RefreshIfNeeded(nil, cred)
}

func mapStainlessOS(platform string) string {
	switch strings.ToLower(platform) {
	case "darwin":
		return "MacOS"
	case "windows", "win32":
		return "Windows"
	case "linux":
		return "Linux"
	case "freebsd":
		return "FreeBSD"
	default:
		return "Other:" + strings.ToLower(platform)
	}
}

func mapStainlessArch(arch string) string {
	switch strings.ToLower(arch) {
	case "amd64", "x64":
		return "x64"
	case "arm64", "aarch64":
		return "arm64"
	case "386", "x86", "ia32":
		return "x86"
	default:
		return "other:" + strings.ToLower(arch)
	}
}

// buildHeaders assembles the request headers, including the per-session
// identity (X-Claude-Code-Session-Id) that lets Anthropic distinguish
// concurrent sessions under one OAuth subscription — mirroring Claude
// Code's own CLI. sessionID is omitted from the headers when empty.
func buildHeaders(accessToken, sessionID string) map[string]string {
	headers := map[string]string{
		"Authorization":     "Bearer " + accessToken,
		"Content-Type":      "application/json",
		"Accept":            "text/event-stream",
		"anthropic-version": "2023-06-01",
		"anthropic-beta":    strings.Join(OAuthBetas, ","),
		"anthropic-dangerous-direct-browser-access": "true",
		"User-Agent":                  UserAgent(),
		"X-Stainless-Arch":            mapStainlessArch(runtime.GOARCH),
		"X-Stainless-Lang":            "go",
		"X-Stainless-OS":              mapStainlessOS(runtime.GOOS),
		"X-Stainless-Package-Version": SDKVersion,
		"X-Stainless-Retry-Count":     "0",
		"X-Stainless-Runtime":         "go",
		"X-Stainless-Runtime-Version": runtime.Version(),
		"X-Stainless-Timeout":         "600",
		"x-app":                       "cli",
	}
	if sessionID != "" {
		headers["X-Claude-Code-Session-Id"] = sessionID
	}
	return headers
}

// MapThinkingLevel maps Console thinking levels to Anthropic output
// effort. Claude has no "none"/"minimal" — those omit the param.
func MapThinkingLevel(level string) string {
	switch level {
	case "low", "medium", "high", "xhigh", "max":
		return level
	default:
		return ""
	}
}

// ClaudeCodeSystemInstruction is the identity block Anthropic requires as
// the first system block on OAuth (subscription) requests. Without it the
// premium models reject the call with an opaque 429 rate_limit_error;
// only Haiku answers. Claude Code's own CLI sends the same line.
const ClaudeCodeSystemInstruction = "You are Claude Code, Anthropic's official CLI for Claude."

// BuildRequestBody assembles the Messages request: the required Claude Code
// identity block ahead of the caller's system prompt, thinking (the
// interleaved beta keeps budgeted thinking working with tool use),
// optional effort mapping, ephemeral cache breakpoints.
func BuildRequestBody(modelID, systemPrompt string, messages []any, toolDefs []tools.Definition, retention loop.CacheRetention, thinkingLevel string) map[string]any {
	trimmed := strings.TrimSpace(systemPrompt)
	body := map[string]any{
		"model":      modelID,
		"max_tokens": MaxOutputTokens,
		"thinking":   thinkingConfig(modelID),
	}
	if effort := MapThinkingLevel(thinkingLevel); effort != "" && supportsEffort(modelID) {
		body["output_config"] = map[string]any{"effort": effort}
	}
	system := []any{map[string]any{"type": "text", "text": ClaudeCodeSystemInstruction}}
	if trimmed != "" {
		block := map[string]any{"type": "text", "text": trimmed}
		if retention != loop.CacheNone {
			block["cache_control"] = CacheControl(retention)
		}
		system = append(system, block)
	}
	body["system"] = system
	body["messages"] = ConvertMessages(messages, retention)
	if converted := ConvertTools(toolDefs, retention); len(converted) > 0 {
		body["tools"] = converted
	}
	body["stream"] = true
	return body
}

// CacheControl is the cache marker for a retention. Long retention asks for
// the one-hour lifetime so a pause past five minutes does not wipe the cache.
func CacheControl(retention loop.CacheRetention) map[string]any {
	marker := map[string]any{"type": "ephemeral"}
	if retention == loop.CacheLong {
		marker["ttl"] = "1h"
	}
	return marker
}

// AppendTail adds per-request context to the final user message, after its
// cache breakpoint, so the cached prefix is unaffected by it.
func AppendTail(body map[string]any, tail string) {
	if strings.TrimSpace(tail) == "" {
		return
	}
	msgs, ok := body["messages"].([]ClaudeMessage)
	if !ok || len(msgs) == 0 {
		return
	}
	last := &msgs[len(msgs)-1]
	last.Content = append(last.Content, map[string]any{"type": "text", "text": loop.TrailingTailText(tail)})
}

// sseFrame is one named Anthropic SSE frame. Unlike the shared parser, the
// event name (message_start, content_block_delta, ...) is significant.
type sseFrame struct {
	event string
	data  map[string]any
}

// parseAnthropicSSE yields named frames, skipping [DONE]/blanks/malformed
// chunks.
func parseAnthropicSSE(ctx context.Context, r io.Reader, handle func(sseFrame) error) error {
	watch := slowpath.Begin()
	defer watch.Finish(slowpath.SourceClaude, "anthropic-stream")

	scanner := bufio.NewScanner(r)
	scanner.Buffer(make([]byte, 64*1024), shared.SSEMaxEventBytes)
	currentEvent := ""
	for scanner.Scan() {
		select {
		case <-ctx.Done():
			return ctx.Err()
		default:
		}
		line := strings.TrimSpace(scanner.Text())
		switch {
		case strings.HasPrefix(line, "event:"):
			currentEvent = strings.TrimSpace(strings.TrimPrefix(line, "event:"))
		case strings.HasPrefix(line, "data:"):
			payload := strings.TrimSpace(strings.TrimPrefix(line, "data:"))
			event := currentEvent
			if event == "" {
				event = "message"
			}
			currentEvent = ""
			if payload == "" || payload == "[DONE]" {
				continue
			}
			decodeStart := time.Now()
			var data map[string]any
			decodeErr := json.Unmarshal([]byte(payload), &data)
			watch.Decode(time.Since(decodeStart))
			if decodeErr != nil {
				continue
			}
			if err := handle(sseFrame{event: event, data: data}); err != nil {
				return err
			}
			watch.Frame()
		}
	}
	return scanner.Err()
}

// toolCallState accumulates one tool_use block across content events.
type toolCallState struct {
	index     int
	id        string
	name      string
	arguments strings.Builder
	finalized bool
}

// NormalizeUsage maps Anthropic usage blocks to agent TurnUsage. Missing
// usage → cacheStatus "unknown", never a forced miss; retention "none"
// with no cache fields → "unsupported".
func NormalizeUsage(input, output map[string]any, retention loop.CacheRetention) *loop.TurnUsage {
	if input == nil && output == nil {
		return nil
	}
	prompt, hasPrompt := shared.NumberField(input, "input_tokens")
	if !hasPrompt {
		return nil
	}
	cached, hasCached := shared.NumberField(input, "cache_read_input_tokens")
	created, _ := shared.NumberField(input, "cache_creation_input_tokens")
	out, _ := shared.NumberField(output, "output_tokens")
	cacheRead := 0.0
	if hasCached {
		cacheRead = cached
	}
	var status loop.CacheStatus
	switch {
	case hasCached:
		if cached > 0 {
			status = loop.CacheHit
		} else if cached == 0 {
			status = loop.CacheMiss
		} else {
			status = loop.CacheUnknown
		}
	case retention == loop.CacheNone:
		status = loop.CacheUnsupported
	default:
		status = loop.CacheUnknown
	}
	in := prompt
	if hasCached {
		in = prompt - cached
		if in < 0 {
			in = 0
		}
	}
	return &loop.TurnUsage{
		Input: int(in), CacheRead: int(cacheRead), CacheWrite: int(created),
		Output: int(out), TotalTokens: int(prompt + created + out),
		CacheStatus: status,
	}
}

var gzipGate shared.GzipGate

// doRequest posts one Messages request with retry on 429/529. A 429 that
// survives the retry budget is surfaced to the caller as-is: the selected
// model is the only model that answers.
// Headers are rebuilt on every attempt (cheap) so a version adopted via
// AdoptRequiredClaudeCodeVersion mid-loop is picked up immediately.
func (p *Provider) doRequest(ctx context.Context, url, accessToken, sessionID string, body map[string]any) (*http.Response, error) {
	rawBody, err := json.Marshal(body)
	if err != nil {
		return nil, err
	}
	shared.DumpRequest("claude", sessionID, rawBody)
	var gzipped bool
	attempt := func(payload []byte) (*http.Response, error) {
		var wireBody []byte
		wireBody, gzipped = gzipGate.Encode(payload)
		httpReq, err := http.NewRequestWithContext(ctx, "POST", url, bytes.NewReader(wireBody))
		if err != nil {
			return nil, err
		}
		if gzipped {
			httpReq.Header.Set("Content-Encoding", "gzip")
		}
		for k, v := range buildHeaders(accessToken, sessionID) {
			httpReq.Header.Set(k, v)
		}
		return p.httpClient().Do(httpReq)
	}
	var resp *http.Response
	for attemptN := 0; attemptN < 3; attemptN++ {
		if ctx.Err() != nil {
			return nil, ctx.Err()
		}
		resp, err = attempt(rawBody)
		if err != nil {
			return nil, err
		}
		if resp.StatusCode >= 200 && resp.StatusCode < 300 {
			return resp, nil
		}
		retryable := resp.StatusCode == 429 || resp.StatusCode == 529 ||
			resp.Header.Get("x-should-retry") == "true"
		raw, _ := io.ReadAll(io.LimitReader(resp.Body, 64*1024))
		resp.Body.Close()
		if gzipped && resp.StatusCode == http.StatusUnsupportedMediaType {
			gzipGate.Disable()
			continue
		}
		if AdoptRequiredClaudeCodeVersion(string(raw)) && attemptN < 2 {
			// The pinned wire version is stale; retry immediately with the
			// server-named version instead of spending the attempt budget
			// on a rejection that would just repeat.
			continue
		}
		if !retryable || attemptN == 2 {
			return nil, shared.HTTPError("Claude", resp.StatusCode, resp.Status, strings.NewReader(string(raw)))
		}
		wait := time.Duration(1000*(1<<attemptN)) * time.Millisecond
		if wait > 6*time.Second {
			wait = 6 * time.Second
		}
		if retryAfter := resp.Header.Get("retry-after"); retryAfter != "" {
			var secs float64
			if _, err := fmt.Sscanf(retryAfter, "%f", &secs); err == nil && secs > 0 {
				wait = time.Duration(secs * float64(time.Second))
				if wait > 10*time.Second {
					wait = 10 * time.Second
				}
			}
		}
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(wait):
		}
	}
	return nil, fmt.Errorf("Claude request exceeded retry limit")
}

// stopError reports the stop reasons whose output must be discarded. They
// arrive on a successful stream, so nothing else would flag them.
func stopError(stopReason, refusalCategory string) error {
	switch stopReason {
	case "refusal":
		if refusalCategory != "" {
			return fmt.Errorf("Claude declined this request (%s). Rephrase it or pick another model.", refusalCategory)
		}
		return fmt.Errorf("Claude declined this request. Rephrase it or pick another model.")
	case "schema_enforcement_failed":
		return fmt.Errorf("Claude could not produce output matching the required schema. Try again.")
	}
	return nil
}

func cutOffNotice(stopReason string) string {
	switch stopReason {
	case "max_tokens":
		return "\n\n_Reply cut off: output limit reached._"
	case "model_context_window_exceeded":
		return "\n\n_Reply cut off: the context window is full._"
	}
	return ""
}

// RunTurn implements loop.Provider: one streaming assistant turn.
func (p *Provider) RunTurn(ctx context.Context, req loop.TurnRequest, events *stream.Stream[loop.Event]) error {
	cred, err := p.loadCredential(req.AccountID)
	if err != nil {
		events.Fail(err)
		return err
	}
	// A real request refreshes the cache itself; drop any pending warm.
	cancelWarm(req.ConversationID)
	body := BuildRequestBody(req.Model, req.SystemPrompt, req.Messages, req.Tools, req.CacheRetention, req.ThinkingLevel)
	AppendTail(body, req.Tail)
	if userID := metadataUserID(req.ConversationID); userID != "" {
		body["metadata"] = map[string]any{"user_id": userID}
	}
	resp, err := p.doRequest(ctx, MessagesURL(p.baseURL()), cred.AccessToken, req.ConversationID, body)
	if err != nil {
		events.Fail(err)
		return err
	}
	defer resp.Body.Close()

	calls := map[int]*toolCallState{}
	var inputUsage, outputUsage map[string]any
	var stopReason, refusalCategory string
	completed := false
	adaptive := thinkingConfig(req.Model)["type"] == "adaptive"

	emitFinal := func(state *toolCallState) {
		if state.finalized || state.id == "" || state.name == "" {
			return
		}
		state.finalized = true
		args := state.arguments.String()
		if args == "" {
			args = "{}"
		}
		events.Push(loop.Event{Kind: loop.EventToolCall, Call: &tools.ToolCall{
			ID: state.id, Name: state.name, Arguments: json.RawMessage(args),
		}})
	}

	parseErr := parseAnthropicSSE(ctx, resp.Body, func(f sseFrame) error {
		switch f.event {
		case "error":
			msg := "Claude stream error"
			if e, ok := f.data["error"].(map[string]any); ok {
				if m, ok := e["message"].(string); ok && m != "" {
					msg = m
				}
			}
			return fmt.Errorf("%s", msg)
		case "message_start":
			if message, ok := f.data["message"].(map[string]any); ok {
				if usage, ok := message["usage"].(map[string]any); ok {
					inputUsage = usage
				}
			}
		case "content_block_start":
			index, _ := f.data["index"].(float64)
			block, _ := f.data["content_block"].(map[string]any)
			if block == nil {
				break
			}
			if block["type"] != "tool_use" {
				break
			}
			id, _ := block["id"].(string)
			name, _ := block["name"].(string)
			if id == "" || name == "" {
				break
			}
			state := &toolCallState{index: int(index), id: id, name: name}
			calls[int(index)] = state
		case "content_block_delta":
			index, _ := f.data["index"].(float64)
			delta, _ := f.data["delta"].(map[string]any)
			if delta == nil {
				break
			}
			switch delta["type"] {
			case "text_delta":
				if text, _ := delta["text"].(string); text != "" {
					events.Push(loop.Event{Kind: loop.EventText, Text: text})
				}
			case "thinking_delta":
				if text, _ := delta["thinking"].(string); text != "" {
					// Each title is a whole line in its own delta; a blank line keeps
					// markdown from joining them.
					if adaptive {
						text = strings.TrimSpace(text) + "\n\n"
					}
					events.Push(loop.Event{Kind: loop.EventThinking, Text: text})
				}
			case "input_json_delta":
				if fragment, ok := delta["partial_json"].(string); ok {
					if state, ok := calls[int(index)]; ok {
						state.arguments.WriteString(fragment)
					}
				}
			}
		case "content_block_stop":
			index, _ := f.data["index"].(float64)
			if state, ok := calls[int(index)]; ok {
				emitFinal(state)
			}
		case "message_stop":
			completed = true
		case "message_delta":
			if usage, ok := f.data["usage"].(map[string]any); ok {
				outputUsage = usage
			}
			if delta, ok := f.data["delta"].(map[string]any); ok {
				stopReason, _ = delta["stop_reason"].(string)
				if details, ok := delta["stop_details"].(map[string]any); ok {
					refusalCategory, _ = details["category"].(string)
				}
			}
		}
		return nil
	})

	if parseErr == nil && !completed && stopReason == "" {
		parseErr = shared.ErrStreamCut
	}
	// Flush calls whose stop event never came, unless the reply broke off and
	// their arguments with it.
	if parseErr == nil {
		for _, state := range calls {
			emitFinal(state)
		}
	}
	usage := NormalizeUsage(inputUsage, outputUsage, req.CacheRetention)
	if usage == nil {
		status := loop.CacheUnknown
		if req.CacheRetention == loop.CacheNone {
			status = loop.CacheUnsupported
		}
		usage = &loop.TurnUsage{CacheStatus: status}
	}
	events.Push(loop.Event{Kind: loop.EventUsage, Usage: usage})
	if parseErr != nil {
		events.Fail(parseErr)
		return parseErr
	}
	if err := stopError(stopReason, refusalCategory); err != nil {
		events.Fail(err)
		return err
	}
	if notice := cutOffNotice(stopReason); notice != "" && len(calls) == 0 {
		events.Push(loop.Event{Kind: loop.EventText, Text: notice, StopReason: loop.StopMaxTok})
	}
	p.scheduleWarm(req, body, usage)
	events.Complete()
	return nil
}
