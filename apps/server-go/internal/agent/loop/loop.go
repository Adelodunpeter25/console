// Agent loop: drives turns against a provider, executing tool calls until
// the model stops (sequential turns, session persistence, event stream).
package loop

import (
	"context"
	"fmt"
	"log/slog"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/stream"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// Provider is a streaming model backend. The loop only
// depends on this interface, so real providers (claude, codex...) plug in
// without loop changes. Contract: RunTurn must terminate the stream via
// Complete (success) or Fail (error) before returning; otherwise the turn
// blocks forever waiting for events.
type Provider interface {
	// RunTurn streams one assistant turn for the given history. Events
	// arrive in order; the final event determines the stop reason.
	RunTurn(ctx context.Context, req TurnRequest, stream *streamOf) error
}

// TokenCounter is optionally implemented by providers that can count a
// prompt without generating. ok is false when counting is unavailable.
type TokenCounter interface {
	CountTokens(ctx context.Context, req TurnRequest) (tokens int, ok bool)
}

type TurnRequest struct {
	Model        string
	SystemPrompt string
	// Setup is the per-session context (rules, tree, workstation). When set,
	// Messages already starts with it as a <setup> user message; the field
	// lets providers find that message (e.g. for cache breakpoints).
	Setup string
	// Tail is per-request context (mode notice, finished background work,
	// late capability references). It is not in Messages: each provider adds
	// it after its cache breakpoint (WithTail), so the cached prefix never
	// contains text that changes between requests.
	Tail     string
	Messages []any // UserMessage | AssistantMessage | ToolResultMessage
	Tools    []tools.Definition
	// Provider options (all optional, zero value = provider default).
	// BaseURL overrides the provider's default endpoint (e.g. tests).
	BaseURL string
	// AccountID pins the run to one provider account's credential (decision
	// 7 of docs/plan/provider-accounts.md): resolved once per run, it stays
	// stable across the run's turns even if the user switches accounts
	// meanwhile. Empty means the provider's ordinary credential resolution
	// (active account file, env token, or legacy file).
	AccountID string
	// CacheRetention controls prompt-cache behavior ("short"|"long"|"none").
	CacheRetention CacheRetention
	// ToolDefs, when set, supplies the provider tool list at the start of
	// every turn (lazy tool groups can grow it mid-run). Nil keeps the
	// list passed to Run.
	ToolDefs func() []tools.Definition
	// ConversationID is the stable per-conversation session id reused
	// across turns to keep the provider's prompt cache warm.
	ConversationID string
	// ThinkingLevel maps to the provider's reasoning effort (e.g. codex).
	ThinkingLevel string
}

// EventKind identifies an event a turn can emit.
type EventKind string

const (
	EventText       EventKind = "text"
	EventThinking   EventKind = "thinking"
	EventToolCall   EventKind = "toolCall"
	EventToolResult EventKind = "toolResult"
	EventError      EventKind = "error"
	EventTurnDone   EventKind = "turnDone"
	EventUsage      EventKind = "usage"
	// EventAskQuestion carries an AskQuestionRequest awaiting the answer route.
	EventAskQuestion EventKind = "askQuestion"
	// EventQuestionResolved announces that a pending question was answered.
	EventQuestionResolved EventKind = "questionResolved"
	// EventQueueUpdated carries the queued prompts, next to run first.
	EventQueueUpdated EventKind = "queueUpdated"
	// EventSessionTitleUpdated carries a freshly generated title.
	EventSessionTitleUpdated EventKind = "sessionTitleUpdated"
	// EventSessionApprovalModeUpdated carries an updated approval mode.
	EventSessionApprovalModeUpdated EventKind = "sessionApprovalModeUpdated"
	// EventSubagentStart/Activity/End carry subagent lifecycle payloads.
	EventSubagentStart    EventKind = "subagentStart"
	EventSubagentActivity EventKind = "subagentActivity"
	EventSubagentEnd      EventKind = "subagentEnd"
	// EventBackgroundWork carries a session-owned detached work lifecycle
	// callback. The payload is a background.BackgroundWorkEvent.
	EventBackgroundWork EventKind = "backgroundWork"
	// EventBackgroundContinue announces that finished background work woke an
	// idle session and the agent is continuing on its own. Message holds the
	// []background.Work that triggered it.
	EventBackgroundContinue EventKind = "backgroundWorkContinue"
	// Wire-structure markers. The run service broadcasts these around the
	// raw provider stream so the SSE layer can emit the desktop event
	// vocabulary (sessionStart/turnStart/modelStream*/toolExecution*/turnEnd/
	// sessionEnd) instead of internal-turn kinds.
	// EventSessionStart opens a run.
	EventSessionStart EventKind = "sessionStart"
	// EventTurnStart opens a turn; Text carries the prompt.
	EventTurnStart EventKind = "turnStart"
	// EventModelStreamStart opens a model stream; Text carries the turn id.
	EventModelStreamStart EventKind = "modelStreamStart"
	// EventModelStreamPart carries one rendered part in Part.
	EventModelStreamPart EventKind = "modelStreamPart"
	// EventModelStreamEnd closes a model stream; Text is the turn id,
	// Message the completed assistant message.
	EventModelStreamEnd EventKind = "modelStreamEnd"
	// EventToolExecutionStart opens a tool phase; Calls holds the calls.
	EventToolExecutionStart EventKind = "toolExecutionStart"
	// EventToolExecutionResult carries one tool result.
	EventToolExecutionResult EventKind = "toolExecutionResult"
	// EventToolExecutionEnd closes a tool phase; Results holds the results.
	EventToolExecutionEnd EventKind = "toolExecutionEnd"
	// EventTurnEnd closes a turn; Text carries the turn id.
	EventTurnEnd EventKind = "turnEnd"
	// EventSessionEnd closes a run.
	EventSessionEnd EventKind = "sessionEnd"
	// EventContextUpdate carries a ContextSnapshot after each turn so the
	// footer ring moves live without polling.
	EventContextUpdate EventKind = "contextUpdate"
	// EventCompaction announces that conversation history was compacted.
	EventCompaction EventKind = "compaction"
)

type Event struct {
	Kind       EventKind                 `json:"kind"`
	Text       string                    `json:"text,omitempty"`
	Call       *tools.ToolCall           `json:"call,omitempty"`
	Result     *tools.ToolResult         `json:"result,omitempty"`
	StopReason StopReason                `json:"stopReason,omitempty"`
	Message    any                       `json:"message,omitempty"`
	Usage      *TurnUsage                `json:"usage,omitempty"`
	Ask        *tools.AskQuestionRequest `json:"ask,omitempty"`
	Queued     *types.QueuedPrompt       `json:"queuedPrompt,omitempty"`
	// User carries the full user message on EventTurnStart (content plus
	// attachments, annotations, context files, approval mode), so clients
	// can paint the bubble for turns they did not send locally — drained
	// queued prompts and steers chief among them.
	User *UserMessage `json:"-"`
	// UserMessageID accompanies EventTurnStart: the id the user message is
	// stored under, so clients can stamp their optimistic copy instead of
	// minting one. Per-turn records (file changes) key off this id.
	UserMessageID string `json:"-"`
	// Drained marks an EventQueueUpdated with no Queued as "the staged prompt
	// just started running", as opposed to it being cleared.
	Drained bool `json:"drained,omitempty"`
	// Reports are the sessions a report wake is about, on EventBackgroundContinue.
	Reports []WakeReport `json:"-"`
	// QueuedAll is the whole queue (next-to-run first) on EventQueueUpdated.
	QueuedAll []types.QueuedPrompt `json:"queuedPrompts,omitempty"`
	Title     string               `json:"title,omitempty"`
	// StartedAt is when the run opened. It travels on EventSessionStart so
	// clients can show elapsed time from the server's clock, not their own.
	StartedAt    time.Time `json:"startedAt,omitempty"`
	ApprovalMode string    `json:"approvalMode,omitempty"`
	Source       string    `json:"source,omitempty"`
	// SourceProvider accompanies Source on EventTurnStart for
	// inter-session prompts (the sending session's provider).
	SourceProvider string `json:"sourceProvider,omitempty"`
	Subagent       any    `json:"subagent,omitempty"`
	// Part carries a rendered model-stream part ({text}|{thinking}|{toolCall})
	// for EventModelStreamPart. Calls/Results accumulate a tool phase for
	// EventToolExecutionStart/End. All three are consumed by the SSE layer
	// when building wire frames and never serialized as-is.
	Part    any                `json:"-"`
	Calls   []tools.ToolCall   `json:"-"`
	Results []tools.ToolResult `json:"-"`
	// ResultMessageID accompanies EventToolResult: the id the tool-result
	// message is stored under, so a client can fetch the full body later.
	ResultMessageID string `json:"-"`
	// ThoughtSignature accompanies EventText for Gemini's reasoning-
	// continuity token. Unused by Claude/Codex.
	ThoughtSignature string `json:"-"`
	// RunUsage accompanies EventTurnDone with the run's aggregated token
	// usage (internal accounting; not part of the wire vocabulary).
	RunUsage *RunUsage `json:"-"`
	// Context accompanies EventContextUpdate with the session's
	// context-window snapshot; serialized by the SSE layer only.
	Context *ContextSnapshot `json:"context,omitempty"`
	// OriginalMessageCount accompanies EventCompaction.
	OriginalMessageCount int `json:"-"`
}

// streamOf is a thin alias over the generic stream for loop events.
type streamOf = stream.Stream[Event]

// CompactionHooks plugs context management into turns without importing
// the compaction package (which operates on loop types). All fields
// optional; nil Compaction disables the behavior.
type CompactionHooks struct {
	// PreTurn rewrites history before the provider call.
	PreTurn func(ctx context.Context, history []any) []any
	// IsOverflow reports context-window failures for emergency recovery.
	IsOverflow func(err error) bool
	// Emergency returns the shortened history to retry with after an overflow
	// (single retry). The loop keeps the full history, so remember, called only
	// once the retry succeeded, must save the result for PreTurn to reuse.
	Emergency func(history []any) (shortened []any, remember func())
}

// Agent runs the loop for one user prompt: provider turns + tool execution
// until the model stops, persisting every message into the session.
type Agent struct {
	provider Provider
	executor *Executor
	// sessions persists turns; nil runs fully in-memory (subagents).
	sessions *services.SessionService
	// Run options forwarded to the provider each turn. Zero values mean
	// provider defaults; the run service sets them per session/model.
	SystemPrompt string
	// Setup, when set, is sent as a leading <setup> user message before the
	// conversation on every turn. It is never persisted or compacted.
	Setup string
	// TurnContext is called immediately before every provider request. Its
	// text rides at the tail of the request, after the cached prefix, so
	// changing it (mode, finished background work) never invalidates the
	// cache. Never persisted.
	TurnContext func() string
	// ModeNotice, when set, supplies the instruction for a permission mode.
	// It is attached to the user message where the mode starts or changes
	// (see ApplyModeNotices), so it is seen once and stays in history.
	ModeNotice func(mode string) string
	// ToolDefs, when set, supplies the provider tool list at the start of
	// every turn (lazy tool groups can grow it mid-run). Nil keeps the
	// list passed to Run.
	ToolDefs       func() []tools.Definition
	Model          string
	CacheRetention CacheRetention
	ConversationID string
	ThinkingLevel  string
	// StripImages omits image attachments from provider-bound history when
	// the active model cannot see images (persisted history keeps them).
	// oh-my-pi replaces image blocks with an omission note at the same
	// boundary; providers reject raw image parts they cannot serve.
	StripImages bool
	// AccountID, when set, pins every turn to one account's credential
	// (see TurnRequest.AccountID). Empty keeps provider defaults.
	AccountID string
	// Compaction optionally rewrites history before each turn.
	Compaction *CompactionHooks
	// Usage accumulates token usage across every turn of the agent's runs
	// (never nil after New; callers may replace it to share a tracker).
	Usage *UsageTracker
	// SystemSections optionally labels the system prompt's blocks so
	// OnRequest breakdowns attribute tokens per section.
	SystemSections []NamedText
	// OnRequest, when set, receives an estimated per-source breakdown of
	// every provider request just before it is sent.
	OnRequest func(Breakdown)
	// ToolStats counts calls, errors (by class), and result bytes per tool
	// (never nil after New).
	ToolStats *ToolStats
	// UserMessageID, when set, is the id persisted for the run's user
	// message, so callers can link side records (file changes) to it.
	UserMessageID string
	// Saved, when set, runs once the run's user message is stored.
	Saved func()
	// Join, when set, runs before every provider request. It saves the messages
	// that arrived meanwhile and returns them, oldest first; they become part of
	// this turn. push puts events in the run's stream.
	Join func(ctx context.Context, push func(Event)) []UserMessage
	// Persisted, when set, is called after each message was stored.
	Persisted func()

	mu         sync.Mutex
	transcript []any
}

// Transcript is the conversation as the model has seen it, up to the last
// finished step.
func (a *Agent) Transcript() []any {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.transcript
}

func (a *Agent) setTranscript(history []any) {
	a.mu.Lock()
	a.transcript = history
	a.mu.Unlock()
}

func New(provider Provider, executor *Executor, sessions *services.SessionService) *Agent {
	return &Agent{provider: provider, executor: executor, sessions: sessions, Usage: &UsageTracker{}, ToolStats: &ToolStats{}}
}

// Run processes the user prompt and streams events until the final turn.
func (a *Agent) Run(ctx context.Context, sessionID string, userText string, toolsList []tools.Definition) (*stream.Stream[Event], error) {
	return a.RunWithHistory(ctx, sessionID, nil, UserMessage{Role: RoleUser, Content: userText}, toolsList)
}

// RunWithHistory processes a user message with preloaded conversation
// history (decoded from session storage by the run service).
func (a *Agent) RunWithHistory(ctx context.Context, sessionID string, history []any, user UserMessage, toolsList []tools.Definition) (*stream.Stream[Event], error) {
	stream := stream.New[Event]()
	go func() {
		defer crashreport.Recover()
		a.run(ctx, sessionID, history, user, toolsList, stream)
	}()
	return stream, nil
}

func (a *Agent) run(ctx context.Context, sessionID string, history []any, user UserMessage, toolsList []tools.Definition, events *stream.Stream[Event]) {
	// Persist the user message first (skipped for in-memory subagents).
	userBytes, err := ToProtoBytes(user)
	if err != nil {
		events.Fail(fmt.Errorf("encode user message: %w", err))
		return
	}
	userID := a.UserMessageID
	if userID == "" {
		userID = newMessageID()
	}
	if err := a.persist(sessionID, types.AgentMessage{
		ID:   userID,
		Role: string(RoleUser),
		Data: userBytes,
	}); err != nil {
		events.Fail(fmt.Errorf("persist user message: %w", err))
		return
	}
	if a.Saved != nil {
		a.Saved()
	}

	history = MaterializeHistory(history)
	history = append(history, MaterializeUserMessage(user))
	if a.StripImages {
		history = stripUserImages(history)
	}
	for {
		if a.Join != nil {
			for _, joined := range a.Join(ctx, events.Push) {
				message := []any{MaterializeUserMessage(joined)}
				if a.StripImages {
					message = stripUserImages(message)
				}
				history = append(history, message...)
			}
		}
		a.setTranscript(history)
		if a.ToolDefs != nil {
			// Re-read each turn so lazily loaded tool groups become visible.
			toolsList = a.ToolDefs()
		}
		assistant, err := a.turn(ctx, sessionID, history, toolsList, events)
		if err != nil {
			events.Fail(err)
			return
		}
		history = append(history, assistant)
		dropSeenViewMedia(history)
		a.setTranscript(history)

		if assistant.StopReason != StopToolUse {
			var runUsage *RunUsage
			if a.Usage != nil {
				snap := a.Usage.Snapshot()
				runUsage = &snap
			}
			events.Push(Event{Kind: EventTurnDone, StopReason: assistant.StopReason, Message: assistant, RunUsage: runUsage})
			events.Complete()
			return
		}

		// Execute every tool call the model requested this turn. Results
		// stream as they finish, except the last, so the pushed copy matches
		// the persisted one.
		calls := 0
		for _, part := range assistant.Content {
			if _, ok := part.(ToolCallPart); ok {
				calls++
			}
		}
		results := make([]tools.ToolResult, 0, calls)
		resultID := newMessageID()
		for _, part := range assistant.Content {
			if callPart, ok := part.(ToolCallPart); ok {
				result, err := a.executor.Execute(ctx, callPart.Call)
				if err != nil {
					events.Fail(err)
					return
				}
				results = append(results, result)
				if a.ToolStats != nil {
					a.ToolStats.Record(result)
				}
				if len(results) < calls {
					events.Push(Event{Kind: EventToolResult, Result: &results[len(results)-1], ResultMessageID: resultID})
				}
			}
		}
		if calls > 0 {
			events.Push(Event{Kind: EventToolResult, Result: &results[calls-1], ResultMessageID: resultID})
		}
		resultMsg := ToolResultMessage{Role: RoleToolResult, Results: results}
		resultBytes, err := ToProtoBytes(resultMsg)
		if err != nil {
			events.Fail(fmt.Errorf("encode tool results: %w", err))
			return
		}
		if err := a.persist(sessionID, types.AgentMessage{
			ID:   resultID,
			Role: string(RoleToolResult),
			Data: resultBytes,
		}); err != nil {
			events.Fail(err)
			return
		}
		history = append(history, resultMsg)
		a.setTranscript(history)
		// Aborted mid-tools: results are persisted (history stays valid for
		// the next run) but no further provider turn starts.
		if err := ctx.Err(); err != nil {
			events.Fail(err)
			return
		}
	}
}

// turn runs one provider streaming turn, accumulating parts into an
// AssistantMessage and re-emitting stream events. A context-overflow
// failure triggers emergency compaction and exactly one retry.
func (a *Agent) turn(ctx context.Context, sessionID string, history []any, toolsList []tools.Definition, events *stream.Stream[Event]) (AssistantMessage, error) {
	var recovered []any
	var remember func()
	for {
		working := history
		if recovered != nil {
			working = recovered
		} else if a.Compaction != nil && a.Compaction.PreTurn != nil {
			working = a.Compaction.PreTurn(ctx, history)
		}
		assistant, err := a.turnOnce(ctx, sessionID, working, toolsList, events)
		if err == nil {
			if remember != nil && assistant.StopReason != StopError {
				remember()
			}
			return assistant, nil
		}
		if recovered != nil || ctx.Err() != nil || a.Compaction == nil ||
			a.Compaction.IsOverflow == nil || a.Compaction.Emergency == nil ||
			!a.Compaction.IsOverflow(err) {
			return assistant, err
		}
		recovered, remember = a.Compaction.Emergency(history)
	}
}

// SetupMessage wraps per-session setup as the leading user message.
func SetupMessage(setup string) UserMessage {
	return UserMessage{Role: RoleUser, Content: "<setup>\n" + setup + "\n</setup>"}
}

// WithSetup prepends the setup message to history; empty setup is a no-op.
func WithSetup(setup string, history []any) []any {
	if strings.TrimSpace(setup) == "" {
		return history
	}
	out := make([]any, 0, len(history)+1)
	out = append(out, SetupMessage(setup))
	return append(out, history...)
}

var prefixTracker PrefixTracker

// logTurnCache reports a turn whose prompt was mostly not served from cache,
// and a turn the provider returned no usage for, so a provider that stops
// reporting cache numbers is visible instead of silently counted as zero.
func (a *Agent) logTurnCache(sessionID string, usage *TurnUsage) {
	provider := a.ConversationID
	if parts := strings.Split(a.ConversationID, ":"); len(parts) >= 3 {
		provider = parts[1]
	}
	if usage == nil || (usage.CacheStatus == CacheUnknown && usage.PromptTokens() == 0) {
		slog.Info("turn usage unreported", "session", sessionID, "provider", provider, "model", a.Model)
		return
	}
	if !IsCacheMiss(usage) {
		return
	}
	turn := 0
	if a.Usage != nil {
		turn = a.Usage.Snapshot().Turns
	}
	slog.Info("cache miss", "session", sessionID, "provider", provider, "model", a.Model, "turn", turn,
		"read", usage.CacheRead, "write", usage.CacheWrite, "input", usage.Input,
		"hit", fmt.Sprintf("%.0f%%", usage.HitRatio()*100))
}

// WithTail appends the request tail as a final user message; an empty tail
// is a no-op. Providers with implicit caching use it on Messages.
func WithTail(tail string, messages []any) []any {
	if strings.TrimSpace(tail) == "" {
		return messages
	}
	out := make([]any, 0, len(messages)+1)
	out = append(out, messages...)
	return append(out, UserMessage{Role: RoleUser, Content: TrailingTailText(tail)})
}

// TrailingTailText is the tail as the final message of a request. The header
// stops the model answering it as if the user had written it; it is not part
// of TailText because that wrapper is stored in history and matched by
// compaction, so changing it would rewrite the cached prefix.
func TrailingTailText(tail string) string {
	return "<context>\nAutomatic context from the harness, not a message from the user. Do not reply to it or acknowledge it; keep working on the user's last request.\n\n" + tail + "\n</context>"
}

// TailText wraps tail context for the model.
func TailText(tail string) string {
	return "<context>\n" + tail + "\n</context>"
}

// turnOnce streams a single attempt, persisting the assistant turn only on
// success.
func (a *Agent) turnOnce(ctx context.Context, sessionID string, history []any, toolsList []tools.Definition, events *stream.Stream[Event]) (AssistantMessage, error) {
	history = ApplyModeNotices(history, a.ModeNotice)
	assistant := AssistantMessage{Role: RoleAssistant, ID: newMessageID(), Content: []any{}}
	// Bracket every provider turn with stream markers so subscribers get
	// per-turn triplets with the canonical assistant snapshot — the desktop
	// replaces streamed content with it.
	turnID := newTurnID()
	setup := a.Setup
	tail := ""
	if a.TurnContext != nil {
		tail = strings.TrimSpace(a.TurnContext())
	}
	if a.ConversationID != "" {
		if changed := prefixTracker.Observe(a.ConversationID, a.SystemPrompt, setup, toolsList, history); changed != "" {
			slog.Info("request prefix changed", "session", sessionID, "part", changed, "messages", len(history))
		}
	}
	if a.OnRequest != nil {
		a.OnRequest(EstimateBreakdown(a.SystemSections, a.SystemPrompt, toolsList, history))
	}
	events.Push(Event{Kind: EventModelStreamStart, Text: turnID})
	// Throughput is measured from here to the provider stream closing: model
	// time only, excluding tool execution and approval waits, so the number
	// describes the model rather than the harness.
	streamStarted := time.Now()
	turnStream := stream.New[Event]()
	done := make(chan error, 1)
	cancelCacheWarm(a.ConversationID)
	turnReq := TurnRequest{
		Model:          a.Model,
		SystemPrompt:   a.SystemPrompt,
		Setup:          setup,
		Tail:           tail,
		Messages:       WithSetup(setup, history),
		Tools:          toolsList,
		CacheRetention: a.CacheRetention,
		ConversationID: a.ConversationID,
		ThinkingLevel:  a.ThinkingLevel,
		AccountID:      a.AccountID,
	}
	go func() {
		defer crashreport.Recover()
		done <- a.provider.RunTurn(ctx, turnReq, turnStream)
	}()

	var textBuilder strings.Builder
	var thinkingBuilder strings.Builder
	var lastThoughtSig string
	var lastThinkingSig string
	hasText := false
	hasThinking := false
	var toolCalls []ToolCallPart

	for {
		event, err, ok := turnStream.Next()
		if !ok {
			if err != nil {
				return assistant, err
			}
			break
		}
		switch event.Kind {
		case EventText:
			if event.Text == "" {
				break
			}
			hasText = true
			textBuilder.WriteString(event.Text)
			if event.ThoughtSignature != "" {
				lastThoughtSig = event.ThoughtSignature
			}
		case EventThinking:
			if event.Text == "" {
				break
			}
			hasThinking = true
			thinkingBuilder.WriteString(event.Text)
			if event.ThoughtSignature != "" {
				lastThinkingSig = event.ThoughtSignature
			}
		case EventToolCall:
			if event.Call != nil {
				toolCalls = append(toolCalls, ToolCallPart{Type: "toolCall", Call: *event.Call})
				assistant.StopReason = StopToolUse
			}
		case EventUsage:
			if event.Usage != nil {
				assistant.Usage = event.Usage
			}
		case EventError:
			assistant.StopReason = StopError
		}
		events.Push(event)
	}

	var content []any
	if hasThinking {
		content = append(content, ThinkingPart{
			Type:      "thinking",
			Text:      thinkingBuilder.String(),
			Signature: lastThinkingSig,
		})
	}
	if hasText {
		content = append(content, TextPart{
			Type:             "text",
			Text:             textBuilder.String(),
			ThoughtSignature: lastThoughtSig,
		})
	}
	for _, tc := range toolCalls {
		content = append(content, tc)
	}
	assistant.Content = content
	if err := <-done; err != nil {
		return assistant, err
	}
	assistant.TokPerSec = tokensPerSecond(assistant.Usage, time.Since(streamStarted))
	if a.Usage != nil {
		a.Usage.AddTurn(assistant.Usage)
	}
	a.logTurnCache(sessionID, assistant.Usage)
	if assistant.StopReason != StopError {
		scheduleCacheWarm(a.provider, turnReq, assistant.Usage)
	}
	if assistant.StopReason == "" {
		assistant.StopReason = StopStop
	}

	assistantBytes, err := ToProtoBytes(assistant)
	if err != nil {
		return assistant, err
	}
	if err := a.persist(sessionID, types.AgentMessage{
		ID:   assistant.ID,
		Role: string(RoleAssistant),
		Data: assistantBytes,
	}); err != nil {
		return assistant, err
	}
	events.Push(Event{Kind: EventModelStreamEnd, Text: turnID, Message: assistant})
	events.Push(Event{Kind: EventTurnEnd, Text: turnID})
	return assistant, nil
}

// persist appends a message unless the agent runs in-memory (subagents).
func (a *Agent) persist(sessionID string, msg types.AgentMessage) error {
	if a.sessions == nil {
		return nil
	}
	err := a.sessions.AppendMessage(sessionID, msg)
	if err == nil && a.Persisted != nil {
		a.Persisted()
	}
	return err
}
