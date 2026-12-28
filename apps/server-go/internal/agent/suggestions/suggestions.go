// Follow-up prompt suggestions: a small model proposes what the user might
// say next, shown as one-click chips once a run settles.
package suggestions

import (
	"context"
	"github.com/MoeForge/moego/json"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/stream"
)

const (
	MaxItems   = 2
	maxRunes   = 80
	systemText = "Predict the user's next message in a coding-agent chat (one-tap chips). " +
		"Accuracy beats coverage: only suggest what the transcript concretely supports, " +
		"keeping named files, tests, errors, versions and directions verbatim. " +
		"Priority: (1) accept the assistant's explicit offer or question with the concrete " +
		"choice - if it asked the user to choose, suggest only its recommended option, or [] " +
		"if none was recommended; (2) fix a named failure or unfinished item - for a failed " +
		"tool, diagnose it, do not blindly retry; (3) the single next step the reply directly implies. " +
		"Return [] rather than invent work: no new features, filler ('continue', 'tell me more'), " +
		"passive requests ('show me the diff'), repeating steps that already succeeded, or " +
		"guessing a preference only the user knows. Fewer than 2 is fine; the two must be " +
		"materially different actions, never paraphrases. " +
		"Write each as the user would type it: short imperative or direct answer, under 80 " +
		"characters, no quotes or markdown. Reply with only a JSON array of at most 2 strings."
)

// Turn is one user/assistant exchange in the recent conversation.
type Turn struct {
	UserText      string
	AssistantText string
}

// Input is the context the suggestion model sees.
type Input struct {
	Turns      []Turn
	ToolDigest string
}

// Parse extracts up to MaxItems usable suggestions from model output.
// Malformed output yields nothing; there is no retry.
func Parse(raw string) []string {
	raw = strings.TrimSpace(raw)
	start, end := strings.Index(raw, "["), strings.LastIndex(raw, "]")
	if start < 0 || end <= start {
		return nil
	}
	var candidates []string
	if err := json.Unmarshal([]byte(raw[start:end+1]), &candidates); err != nil {
		return nil
	}
	seen := map[string]bool{}
	var out []string
	for _, c := range candidates {
		c = strings.Trim(strings.Join(strings.Fields(c), " "), "\"'`")
		key := strings.ToLower(c)
		if c == "" || seen[key] {
			continue
		}
		if len([]rune(c)) > maxRunes {
			continue
		}
		seen[key] = true
		out = append(out, c)
		if len(out) == MaxItems {
			break
		}
	}
	return out
}

// Generate asks the provider for suggestions. accountID pins the call to
// the run's account, like title generation.
func Generate(ctx context.Context, provider loop.Provider, model, thinkingLevel string, in Input, accountID string) []string {
	var prompt strings.Builder
	for i, turn := range in.Turns {
		if i > 0 {
			prompt.WriteString("\n\n---\n\n")
		}
		label := "User said"
		if i == len(in.Turns)-1 {
			label += " (most recent exchange - weight this most)"
		}
		prompt.WriteString(label + ":\n" + turn.UserText + "\n\nAssistant replied:\n" + turn.AssistantText)
	}
	if in.ToolDigest != "" {
		prompt.WriteString("\n\nTools in the most recent exchange (items marked failed did NOT complete - treat them as unfinished): " + in.ToolDigest)
	}
	events := stream.New[loop.Event]()
	req := loop.TurnRequest{
		Model:         model,
		SystemPrompt:  systemText,
		Messages:      []any{loop.UserMessage{Role: loop.RoleUser, Content: prompt.String()}},
		AccountID:     accountID,
		ThinkingLevel: thinkingLevel,
	}
	if err := provider.RunTurn(ctx, req, events); err != nil {
		return nil
	}
	var out strings.Builder
	for {
		event, err, ok := events.Next()
		if !ok || err != nil {
			break
		}
		if event.Kind == loop.EventText {
			out.WriteString(event.Text)
		}
	}
	return Parse(out.String())
}
