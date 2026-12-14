// Token estimation for compaction decisions: ~4 chars per token for
// prose, ~3 for code/JSON/tool output, ~1,000 per inline image. No tokenizer
// dependency; provider-native counting can plug in later.
package compaction

import (
	"github.com/MoeForge/moego/json"
	"math"
	"unicode/utf8"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

const (
	charsPerProseToken = 4.0
	charsPerCodeToken  = 3.0
	imageTokensEach    = 1000
	// Flat per-tool allowance for the JSON input schema.
	toolSchemaOverheadTokens = 400
	defaultWireMarginTokens  = 2000
)

// PayloadEstimate is a wire-payload token estimate with its source.
type PayloadEstimate struct {
	Tokens int
	Source string // "local" (heuristic) — "provider" plugs in later
}

// ContextTokens is the prompt size of history. It uses the provider-reported
// usage of the last assistant turn at or after trustUsageFrom (earlier ones
// describe a prompt that compaction has since replaced) plus an estimate of
// the messages added after it. With no usable usage the whole payload is
// estimated.
func ContextTokens(history []any, trustUsageFrom int, systemPrompt string, defs []tools.Definition) PayloadEstimate {
	for i := len(history) - 1; i >= max(trustUsageFrom, 0); i-- {
		var m *loop.AssistantMessage
		switch a := history[i].(type) {
		case loop.AssistantMessage:
			m = &a
		case *loop.AssistantMessage:
			m = a
		}
		if m == nil || m.Usage == nil || m.StopReason == loop.StopError {
			continue
		}
		if prompt := m.Usage.PromptTokens() + m.Usage.Output; prompt > 0 {
			return PayloadEstimate{Tokens: prompt + EstimateMessageTokens(history[i+1:]), Source: "provider"}
		}
	}
	return EstimatePayloadTokens(history, systemPrompt, defs)
}

// EstimateMessageTokens counts history tokens (message bodies only).
func EstimateMessageTokens(history []any) int {
	totalChars, imageTokens := 0, 0
	for _, m := range history {
		switch msg := m.(type) {
		case loop.UserMessage:
			totalChars += utf8.RuneCountInString(msg.Content) + loop.AnnotationChars(msg.Annotations)
			imageTokens += len(msg.Attachments) * imageTokensEach
		case *loop.UserMessage:
			if msg != nil {
				totalChars += utf8.RuneCountInString(msg.Content) + loop.AnnotationChars(msg.Annotations)
				imageTokens += len(msg.Attachments) * imageTokensEach
			}
		case loop.AssistantMessage:
			totalChars += assistantChars(msg.Content)
		case *loop.AssistantMessage:
			if msg != nil {
				totalChars += assistantChars(msg.Content)
			}
		case loop.ToolResultMessage:
			for _, r := range msg.Results {
				chars, images := resultChars(r.Content)
				totalChars += chars
				imageTokens += images * imageTokensEach
			}
		case *loop.ToolResultMessage:
			if msg != nil {
				for _, r := range msg.Results {
					chars, images := resultChars(r.Content)
					totalChars += chars
					imageTokens += images * imageTokensEach
				}
			}
		}
	}
	return int(math.Ceil(float64(totalChars)/charsPerProseToken)) + imageTokens
}

// EstimatePayloadTokens counts the full wire payload: messages plus the
// system prompt, tool definitions, and a flat wire margin.
func EstimatePayloadTokens(history []any, systemPrompt string, defs []tools.Definition) PayloadEstimate {
	proseChars := utf8.RuneCountInString(systemPrompt)
	codeChars, imageTokens := 0, 0
	for _, m := range history {
		switch msg := m.(type) {
		case loop.UserMessage:
			proseChars += utf8.RuneCountInString(msg.Content) + loop.AnnotationChars(msg.Annotations)
			imageTokens += len(msg.Attachments) * imageTokensEach
		case *loop.UserMessage:
			if msg != nil {
				proseChars += utf8.RuneCountInString(msg.Content) + loop.AnnotationChars(msg.Annotations)
				imageTokens += len(msg.Attachments) * imageTokensEach
			}
		case loop.AssistantMessage:
			p, c := assistantSplit(msg.Content)
			proseChars += p
			codeChars += c
		case *loop.AssistantMessage:
			if msg != nil {
				p, c := assistantSplit(msg.Content)
				proseChars += p
				codeChars += c
			}
		case loop.ToolResultMessage:
			for _, r := range msg.Results {
				chars, images := resultChars(r.Content)
				codeChars += chars
				imageTokens += images * imageTokensEach
			}
		case *loop.ToolResultMessage:
			if msg != nil {
				for _, r := range msg.Results {
					chars, images := resultChars(r.Content)
					codeChars += chars
					imageTokens += images * imageTokensEach
				}
			}
		}
	}
	toolTokens := 0
	for _, d := range defs {
		raw, err := json.Marshal(d)
		if err != nil {
			toolTokens += toolSchemaOverheadTokens
			continue
		}
		toolTokens += int(math.Ceil(float64(len(raw)) / charsPerCodeToken))
	}
	tokens := int(math.Ceil(float64(proseChars)/charsPerProseToken)) +
		int(math.Ceil(float64(codeChars)/charsPerCodeToken)) +
		imageTokens + toolTokens + defaultWireMarginTokens
	return PayloadEstimate{Tokens: tokens, Source: "local"}
}

func assistantChars(content []any) int {
	p, c := assistantSplit(content)
	return p + c
}

func assistantSplit(content []any) (prose, code int) {
	for _, part := range content {
		switch part := part.(type) {
		case loop.TextPart:
			prose += utf8.RuneCountInString(part.Text)
		case loop.ThinkingPart:
			prose += utf8.RuneCountInString(part.Text)
		case loop.ToolCallPart:
			prose += utf8.RuneCountInString(part.Call.Name)
			code += argsChars(part.Call.Arguments)
		case map[string]any:
			if t, _ := part["type"].(string); t == "text" || t == "thinking" {
				if s, _ := part["text"].(string); s != "" {
					prose += utf8.RuneCountInString(s)
				}
			}
		}
	}
	return prose, code
}

func argsChars(args json.RawMessage) int {
	return len(args)
}

// resultChars returns the character count of a tool result's content with
// inline image parts removed, plus the number of images removed. Callers add
// the flat per-image allowance themselves so base64 is never counted as text.
func resultChars(content any) (chars, images int) {
	stripped, images := loop.SplitImageParts(content)
	if s, ok := stripped.(string); ok {
		return utf8.RuneCountInString(s), images
	}
	if stripped == nil {
		return 0, images
	}
	raw, err := json.Marshal(stripped)
	if err != nil {
		return 100, images
	}
	return len(raw), images
}
