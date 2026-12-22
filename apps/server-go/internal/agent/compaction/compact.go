// Compaction entry points: threshold checks, history rewriting, and
// overflow detection.
package compaction

import (
	"github.com/MoeForge/moego/regexp"
	"math"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// Options mirrors CompactionOptions. Summarize, when set with
// SummaryStrategy "llm", produces the narrative summary.
type Options struct {
	Enabled           *bool
	MaxThresholdRatio float64
	// MaxPromptTokens caps the trigger in absolute tokens. On very large
	// windows a percentage fires too late (the model degrades well before the
	// window fills, and every turn re-reads the whole prompt); the trigger is
	// whichever of the ratio and this cap is lower.
	MaxPromptTokens  int
	KeepRecentTokens int
	// MaxCompactedTokens, when >0, caps the estimated size of the compacted
	// history. The kept tail shrinks until the plan fits. 0 uses a default
	// derived from keepRecent.
	MaxCompactedTokens int
	TokenThreshold     int
	MinimumRecentTurns int
	MaxToolResultChars int
	EmergencyChars     int
	SummaryStrategy    string // "structural" (default) or "llm"
	Summarize          func(messages []any) (string, error)
}

// Result mirrors CompactionResult.
type Result struct {
	CompactedMessages []any
	Summary           string
	OriginalCount     int
	TokensBefore      int
	TokensAfter       int
}

func (o Options) enabled() bool {
	return o.Enabled == nil || *o.Enabled
}

func (o Options) keepRecent() int {
	if o.KeepRecentTokens > 0 {
		return o.KeepRecentTokens
	}
	return 40000
}

func (o Options) maxCompacted() int {
	if o.MaxCompactedTokens > 0 {
		return o.MaxCompactedTokens
	}
	return 50_000
}

func (o Options) minRecentTurns() int {
	if o.MinimumRecentTurns > 0 {
		return o.MinimumRecentTurns
	}
	return 3
}

func (o Options) maxToolChars() int {
	if o.MaxToolResultChars > 0 {
		return o.MaxToolResultChars
	}
	return 8000
}

// Compaction triggers at 75% of the window, but never above 600k tokens. The
// ratio leaves headroom for the reply (up to 64k output tokens) on small
// windows, and the cap keeps 1M-window models from running at 850k, where they
// behave worse and each turn re-reads the whole prompt.
const (
	DefaultThresholdRatio  = 0.75
	DefaultMaxPromptTokens = 600_000
)

// ThresholdTokens is the estimated prompt size at which a session is compacted.
func (o Options) ThresholdTokens(contextWindow int) int {
	if o.TokenThreshold > 0 {
		return o.TokenThreshold
	}
	ratio := o.MaxThresholdRatio
	if ratio <= 0 {
		ratio = DefaultThresholdRatio
	}
	limit := int(math.Floor(float64(contextWindow) * ratio))
	maxTokens := o.MaxPromptTokens
	if maxTokens <= 0 {
		maxTokens = DefaultMaxPromptTokens
	}
	if maxTokens < limit {
		limit = maxTokens
	}
	return limit
}

// ThresholdRatioFor is the trigger as a share of the window, for the context
// ring in the UI.
func ThresholdRatioFor(contextWindow int) float64 {
	if contextWindow <= 0 {
		return DefaultThresholdRatio
	}
	return float64(Options{}.ThresholdTokens(contextWindow)) / float64(contextWindow)
}

// ShouldCompact reports whether the context exceeds the threshold, measured by
// ContextTokens.
func ShouldCompact(history []any, trustUsageFrom, contextWindow int, options Options, systemPrompt string, defs []tools.Definition) bool {
	if !options.enabled() || contextWindow <= 0 {
		return false
	}
	return ContextTokens(history, trustUsageFrom, systemPrompt, defs).Tokens >= options.ThresholdTokens(contextWindow)
}

// partition shakes bloated tool output and finds where the kept tail starts.
func partition(history []any, options Options) (shaken []any, cut CutPointResult) {
	keepRecent, minRecent, maxToolChars := options.keepRecent(), options.minRecentTurns(), options.maxToolChars()
	if len(history) <= 4 {
		shaken = ShakeConversation(history, maxToolChars, len(history), true)
	} else {
		shaken = ShakeConversation(history, maxToolChars, ProtectedRecentStart(history, minRecent), false)
	}
	cut = FindCutPoint(shaken, keepRecent, minRecent)
	// The soft keep-recent budget can still leave a huge tail (a marathon
	// tool turn, or several large protected turns). Advance the cut to the
	// next safe boundary until the plan fits the compacted-size target. The
	// estimate builds a whole summary, so it is skipped while the tail alone
	// is over the target: a long turn has thousands of boundaries.
	limit := options.maxCompacted()
	fits := tailStart(shaken, limit)
	for cut.FirstKeptIndex > 0 {
		if cut.FirstKeptIndex >= fits {
			if _, _, retained := retainedEstimate(shaken, cut); retained <= limit {
				break
			}
		}
		next, ok := nextSafeCut(shaken, cut.FirstKeptIndex)
		if !ok {
			break
		}
		cut = next
	}
	return shaken, cut
}

// tailStart is the earliest index whose tail is within limit tokens.
func tailStart(history []any, limit int) int {
	total := 0
	for i := len(history) - 1; i >= 0; i-- {
		total += EstimateMessageTokens(history[i : i+1])
		if total > limit {
			return i + 1
		}
	}
	return 0
}

// retainedEstimate builds the compacted history for a cut with its structural
// summary and returns its estimated size.
func retainedEstimate(shaken []any, cut CutPointResult) ([]any, string, int) {
	older := shaken[:cut.FirstKeptIndex]
	recent := shaken[cut.FirstKeptIndex:]
	return buildCompacted(older, recent)
}

// buildCompacted assembles summary + retained tail for a structural summary.
func buildCompacted(older, recent []any) ([]any, string, int) {
	summary := BuildStructuralSummary(older)
	compacted := joinSummary(summary, older, recent)
	return compacted, summary, EstimateMessageTokens(compacted)
}

// joinSummary puts a summary in front of the retained tail, merged into the
// first kept message when that is a user turn. When the tail holds no request
// of its own (the cut fell inside a long turn), the request being worked on is
// carried over with its attachments and approval mode.
func joinSummary(summary string, older, recent []any) []any {
	if !hasRequest(recent) {
		for i := len(older) - 1; i >= 0; i-- {
			if request, ok := requestOf(older[i]); ok {
				request.Content = summary + summaryEnd + clipRequest(request.Content)
				return append([]any{request}, recent...)
			}
		}
	}
	if len(recent) > 0 {
		if first, ok := withSummaryPrefix(recent[0], summary+summaryEnd); ok {
			return append([]any{first}, recent[1:]...)
		}
	}
	return append([]any{loop.UserMessage{Role: loop.RoleUser, Content: summary}}, recent...)
}

func hasRequest(history []any) bool {
	for _, m := range history {
		if _, ok := requestOf(m); ok {
			return true
		}
	}
	return false
}

// requestOf returns the user's own message, without any summary an earlier
// compaction merged in front of it. Server-injected turns are not requests.
func requestOf(m any) (loop.UserMessage, bool) {
	user, ok := asUser(m)
	if !ok || user.Synthetic {
		return loop.UserMessage{}, false
	}
	if isSummaryMessage(user.Content) {
		if user.Content, ok = mergedRequest(user.Content); !ok {
			return loop.UserMessage{}, false
		}
	}
	return user, true
}

// maxRequestChars bounds a carried request, so a huge paste cannot fill the
// compacted context on its own.
const maxRequestChars = 40000

func clipRequest(text string) string {
	runes := []rune(text)
	if len(runes) <= maxRequestChars {
		return text
	}
	half := maxRequestChars / 2
	return string(runes[:half]) + "\n[…middle of the message omitted…]\n" + string(runes[len(runes)-half:])
}

// OlderThanCut returns the messages a compaction would replace with a
// summary, so a summarizer is given only what is actually discarded and not
// the recent tail that stays verbatim. Nil when nothing can be discarded.
func OlderThanCut(history []any, options Options) []any {
	shaken, cut := partition(history, options)
	if cut.FirstKeptIndex == 0 || len(history) <= 4 {
		return nil
	}
	return shaken[:cut.FirstKeptIndex]
}

// SummaryHeader opens a compaction summary message. A later compaction
// recognises it and carries the earlier summary forward in full instead of
// cutting it to one transcript line.
var SummaryHeader = "[Summary of the earlier conversation, from a previous compaction]\n"

// summaryEnd divides a summary from the user message merged after it. Without
// it the request reads as the summary's last paragraph, and a later compaction
// could not tell the two apart.
const summaryEnd = "\n[End of summary. The user's message follows.]\n\n"

// CompactHistory summarizes older turns into a checkpoint, keeping the
// recent tail intact.
func CompactHistory(history []any, options Options) Result {
	tokensBefore := EstimateMessageTokens(history)
	shaken, cut := partition(history, options)
	if cut.FirstKeptIndex == 0 || len(history) <= 4 {
		tokensAfter := EstimateMessageTokens(shaken)
		if tokensAfter >= tokensBefore {
			return Result{
				CompactedMessages: append([]any{}, history...),
				Summary:           "History too short or cannot be safely partitioned.",
				OriginalCount:     len(history),
				TokensBefore:      tokensBefore,
				TokensAfter:       tokensBefore,
			}
		}
		return Result{
			CompactedMessages: append([]any{}, shaken...),
			Summary:           "History too short or cannot be safely partitioned.",
			OriginalCount:     len(history),
			TokensBefore:      tokensBefore,
			TokensAfter:       tokensAfter,
		}
	}
	compacted, summary, tokensAfter := buildCompacted(shaken[:cut.FirstKeptIndex], shaken[cut.FirstKeptIndex:])
	if tokensAfter >= tokensBefore {
		shakenTokens := EstimateMessageTokens(shaken)
		if shakenTokens >= tokensBefore {
			return Result{
				CompactedMessages: append([]any{}, history...),
				Summary:           "Compaction skipped: no safe token reduction.",
				OriginalCount:     len(history),
				TokensBefore:      tokensBefore,
				TokensAfter:       tokensBefore,
			}
		}
		return Result{
			CompactedMessages: append([]any{}, shaken...),
			Summary:           "Compaction summary skipped: structural summary would not reduce context.",
			OriginalCount:     len(history),
			TokensBefore:      tokensBefore,
			TokensAfter:       shakenTokens,
		}
	}
	return Result{
		CompactedMessages: compacted,
		Summary:           summary,
		OriginalCount:     len(history),
		TokensBefore:      tokensBefore,
		TokensAfter:       tokensAfter,
	}
}

// withSummaryPrefix prepends the checkpoint to the first kept user turn so no
// synthetic assistant reply is needed to separate two user messages.
func withSummaryPrefix(m any, summary string) (any, bool) {
	switch user := m.(type) {
	case loop.UserMessage:
		user.Content = summary + user.Content
		return user, true
	case *loop.UserMessage:
		if user != nil {
			copy := *user
			copy.Content = summary + copy.Content
			return &copy, true
		}
	}
	return nil, false
}

// CompactHistoryWithSummary rewrites history around an externally produced
// (e.g. LLM) summary, mirroring compactHistoryWithSummary.
func CompactHistoryWithSummary(history []any, options Options, summary string) Result {
	shaken, cut := partition(history, options)
	if cut.FirstKeptIndex == 0 || len(history) <= 4 {
		return CompactHistory(history, options)
	}
	compacted := joinSummary(SummaryHeader+summary, shaken[:cut.FirstKeptIndex], shaken[cut.FirstKeptIndex:])
	before, after := EstimateMessageTokens(history), EstimateMessageTokens(compacted)
	if after >= before {
		return CompactHistory(history, options)
	}
	return Result{
		CompactedMessages: compacted,
		Summary:           summary,
		OriginalCount:     len(history),
		TokensBefore:      before,
		TokensAfter:       after,
	}
}

// overflowPatterns mirrors OVERFLOW_MESSAGE_PATTERNS across providers.
var overflowPatterns = []string{
	"input token count exceeds",
	"context_length_exceeded",
	"prompt_too_long",
	"maximum context length",
	"context window",
	"context limit",
	"too many tokens",
}

// IsContextOverflowError reports provider failures meaning the request
// exceeded the context window (recover with emergency compaction + retry).
func IsContextOverflowError(err error) bool {
	if err == nil {
		return false
	}
	message := strings.ToLower(err.Error())
	if containsAny(message, "rate limit", "rate_limit", "per minute") {
		return false
	}
	for _, pattern := range overflowPatterns {
		if strings.Contains(message, pattern) {
			return true
		}
	}
	// Bare 400/413 only counts with a size-related keyword — a 400 from a
	// schema or auth problem must not trigger destructive recovery.
	if !httpCodePattern.MatchString(message) {
		return false
	}
	// Limits on one field or attachment, which a shorter history cannot fix.
	if containsAny(message, "image", "max_tokens", "output tokens", "string too long") {
		return false
	}
	return containsAny(message, "token", "context", "exceed", "too long", "too large")
}

func containsAny(message string, parts ...string) bool {
	for _, part := range parts {
		if strings.Contains(message, part) {
			return true
		}
	}
	return false
}

var httpCodePattern = regexp.MustCompile(`(?:^|\D)(400|413)(?:\D|$)`)
