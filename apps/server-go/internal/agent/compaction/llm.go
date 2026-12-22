// LLM compaction summaries via a text-capable provider: flatten discarded
// turns to a bounded transcript, pack into one user message, and stream a
// narrative summary. Opt-in via Options.SummaryStrategy "llm"; failures
// fall back to structural.
package compaction

import (
	"context"
	"fmt"
	"github.com/MoeForge/moego/json"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/stream"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// SummaryInputMaxChars caps transcript characters sent to the summarizer.
// Sized for summarizers with a 200k-token window or more (about 60k tokens of
// transcript per call), so a long session needs a handful of calls, not dozens.
const SummaryInputMaxChars = 240000

const summaryLineMaxChars = 2000

func argSnippet(args json.RawMessage) string {
	if len(args) == 0 {
		return ""
	}
	var text string
	var v any
	if err := json.Unmarshal(args, &v); err != nil {
		return ""
	}
	if s, ok := v.(string); ok {
		text = s
	} else {
		raw, err := json.Marshal(v)
		if err != nil {
			return ""
		}
		text = string(raw)
	}
	flat := strings.Join(strings.Fields(text), " ")
	if len([]rune(flat)) > 200 {
		return string([]rune(flat)[:200]) + "…"
	}
	return flat
}

func sliceLine(text string) string {
	flat := strings.Join(strings.Fields(text), " ")
	if len([]rune(flat)) > summaryLineMaxChars {
		return string([]rune(flat)[:summaryLineMaxChars]) + "…"
	}
	return flat
}

// userLines renders a user message. A summary left by an earlier compaction is
// kept whole, never cut to a one-line slice, so repeated compaction does not
// erase what the first one preserved.
func userLines(content string) []string {
	var lines []string
	if isSummaryMessage(content) {
		lines = append(lines, "[earlier summary] "+carryForward(content))
		content, _ = mergedRequest(content)
	}
	if strings.TrimSpace(content) != "" {
		lines = append(lines, "[user] "+sliceLine(content))
	}
	return lines
}

// BuildSummaryTranscript flattens discarded turns to transcript lines,
// oldest first.
func BuildSummaryTranscript(history []any) []string {
	var lines []string
	for _, m := range history {
		switch msg := m.(type) {
		case loop.UserMessage:
			lines = append(lines, userLines(msg.Content)...)
			for _, a := range msg.Attachments {
				lines = append(lines, "[user] (image attached: "+a.MimeType+")")
			}
		case *loop.UserMessage:
			if msg != nil {
				lines = append(lines, userLines(msg.Content)...)
				for _, a := range msg.Attachments {
					lines = append(lines, "[user] (image attached: "+a.MimeType+")")
				}
			}
		case loop.AssistantMessage:
			lines = append(lines, transcriptParts(msg.Content)...)
		case *loop.AssistantMessage:
			if msg != nil {
				lines = append(lines, transcriptParts(msg.Content)...)
			}
		case loop.ToolResultMessage:
			lines = append(lines, transcriptResults(msg.Results)...)
		case *loop.ToolResultMessage:
			if msg != nil {
				lines = append(lines, transcriptResults(msg.Results)...)
			}
		}
	}
	return lines
}

func transcriptParts(content []any) []string {
	var lines []string
	for _, part := range content {
		switch part := part.(type) {
		case loop.TextPart:
			if strings.TrimSpace(part.Text) != "" {
				lines = append(lines, "[assistant] "+sliceLine(part.Text))
			}
		case loop.ThinkingPart:
			if strings.TrimSpace(part.Text) != "" {
				lines = append(lines, "[assistant thinking] "+sliceLine(part.Text))
			}
		case loop.ToolCallPart:
			args := argSnippet(part.Call.Arguments)
			if args != "" {
				lines = append(lines, "[tool:"+part.Call.Name+"] "+args)
			} else {
				lines = append(lines, "[tool:"+part.Call.Name+"]")
			}
		}
	}
	return lines
}

func transcriptResults(results []tools.ToolResult) []string {
	var lines []string
	for _, res := range results {
		var raw string
		if s, ok := res.Content.(string); ok {
			raw = s
		} else {
			encoded, err := json.Marshal(res.Content)
			if err != nil {
				continue
			}
			raw = string(encoded)
		}
		if strings.TrimSpace(raw) == "" {
			continue
		}
		tag := "[result]"
		if res.IsError {
			tag = "[result (error)]"
		}
		lines = append(lines, tag+" "+sliceLine(raw))
	}
	return lines
}

// PackSummaryInput packs transcript lines into a single user message within
// budget, keeping the oldest lines. Kept for callers that want one bounded
// message; compaction uses SummarizeWithProvider, which covers every line.
func PackSummaryInput(history []any, maxChars int) []any {
	if maxChars <= 0 {
		maxChars = SummaryInputMaxChars
	}
	var kept []string
	total := 0
	for _, line := range BuildSummaryTranscript(history) {
		if total+len(line)+1 > maxChars {
			kept = append(kept, "[... newer content omitted for length ...]")
			break
		}
		kept = append(kept, line)
		total += len(line) + 1
	}
	if len(kept) == 0 {
		kept = append(kept, "(no prior content)")
	}
	return []any{loop.UserMessage{Role: loop.RoleUser, Content: strings.Join(kept, "\n")}}
}

// SplitSummaryChunks groups transcript lines, in order, into chunks of at most
// maxChars so that every line of the discarded history is summarized. A single
// line longer than the budget is cut to fit.
func SplitSummaryChunks(lines []string, maxChars int) [][]string {
	if maxChars <= 0 {
		maxChars = SummaryInputMaxChars
	}
	var chunks [][]string
	var cur []string
	size := 0
	for _, line := range lines {
		if len(line) > maxChars {
			line = string([]rune(line)[:maxChars/2]) + "…"
		}
		if size+len(line)+1 > maxChars && len(cur) > 0 {
			chunks = append(chunks, cur)
			cur, size = nil, 0
		}
		cur = append(cur, line)
		size += len(line) + 1
	}
	if len(cur) > 0 {
		chunks = append(chunks, cur)
	}
	return chunks
}

const chunkInstruction = "You are updating a running summary of a long coding conversation. Below is the summary so far (if any), then the next part of the transcript. Return one updated summary that replaces the old one, in at most 12000 characters (about 3000 tokens); be aggressively concise and merge duplicates instead of listing every attempt. Use terse sections only as needed: Goal and must-remember instructions; Decisions and why; Files, paths and identifiers; Errors and fixes; Current state; Open tasks. Keep only what later work still needs: the user's goal, every instruction or correction they gave (quote short corrections exactly), decisions and their reasons, exact file paths, symbols, commands and decisive test or error lines, what was changed, the current state of the work, and unresolved tasks. Drop raw tool output beyond decisive lines, repeated retries, dead ends, and anything superseded by a later decision. When newer transcript content contradicts the summary so far, the newer content wins. Never invent facts, and never write vague lines like 'various files were edited'. Return only the summary."

// SummarizeWithProvider summarizes the whole history by walking it in
// order-preserving chunks, carrying the running summary into each call, so a
// long conversation is covered end to end instead of only its first part.
// Empty output is an error (caller falls back to structural). accountID, when
// set, pins the summarizer to one account.
func SummarizeWithProvider(ctx context.Context, provider loop.Provider, modelID string, history []any, systemPrompt, accountID string) (string, error) {
	if systemPrompt == "" {
		systemPrompt = chunkInstruction
	}
	lines := BuildSummaryTranscript(history)
	if len(lines) == 0 {
		lines = []string{"(no prior content)"}
	}
	running := ""
	for _, chunk := range SplitSummaryChunks(lines, SummaryInputMaxChars) {
		var in strings.Builder
		if running != "" {
			in.WriteString("<summary_so_far>\n" + running + "\n</summary_so_far>\n\n")
		}
		in.WriteString("<transcript_part>\n" + strings.Join(chunk, "\n") + "\n</transcript_part>")
		next, err := summarizeOnce(ctx, provider, modelID, systemPrompt, in.String(), accountID)
		if err != nil {
			return "", err
		}
		running = next
	}
	return running, nil
}

func summarizeOnce(ctx context.Context, provider loop.Provider, modelID, systemPrompt, input, accountID string) (string, error) {
	events := stream.New[loop.Event]()
	req := loop.TurnRequest{
		Model: modelID, SystemPrompt: systemPrompt,
		Messages:  []any{loop.UserMessage{Role: loop.RoleUser, Content: input}},
		AccountID: accountID,
	}
	if err := provider.RunTurn(ctx, req, events); err != nil {
		return "", err
	}
	var out strings.Builder
	for {
		event, err, ok := events.Next()
		if !ok || err != nil {
			if err != nil {
				return "", err
			}
			break
		}
		if event.StopReason == loop.StopMaxTok {
			return "", fmt.Errorf("compaction summary was cut off")
		}
		if event.Kind == loop.EventText {
			out.WriteString(event.Text)
		}
	}
	summary := strings.TrimSpace(out.String())
	if summary == "" {
		return "", fmt.Errorf("Empty compaction summary")
	}
	return summary, nil
}
