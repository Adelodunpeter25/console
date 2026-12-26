// Run helpers: model resolution for roles, background title generation,
// and storage record builders.
package run

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"fmt"
	settings "github.com/Adelodunpeter25/console/apps/server-go/internal/services/settings"
	"log/slog"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/roles"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/titles"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/vision"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// generateTitle resolves the session title off the critical path: LLM
// title first, truncation fallback on failure/empty. Applied + broadcast
// only while the stored title is still generic. Uses a fresh provider
// instance so generation never interferes with the running turn.
func (s *Service) generateTitle(sessionID, prompt, providerID, modelID string, hub *Hub, pins *accountPins) {
	// Titles use the configured smol role model, falling back to the run
	// model.
	titleModel := roles.ResolveRoleModel(roles.Smol, s.resolveModel(context.Background(), providerID, modelID), s.roleRef(roles.Smol))
	title := ""
	if provider, err := s.Lookup(titleModel.Provider); err == nil {
		ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
		defer cancel()
		title = titles.Generate(ctx, provider, titleModel.ID, prompt, pins.forProvider(titleModel.Provider))
	}
	if title == "" {
		title = titles.FallbackTitle(prompt)
	}
	header, err := s.sessions.Header(sessionID)
	if err != nil || header == nil || !titles.IsGenericTitle(header.Title) {
		return
	}
	if err := s.sessions.UpdateTitle(sessionID, title); err != nil {
		return
	}
	hub.Broadcast(loop.Event{Kind: loop.EventSessionTitleUpdated, Title: title})
}

// resolveModel returns the catalog entry for a run model, consulting live
// discovery (fetch-once-per-hour cache) before synthesizing a fallback
// with inferred thinking levels for unknown ids.
func (s *Service) resolveModel(ctx context.Context, providerID, modelID string) types.Model {
	if found, ok := providers.FindModel(providerID, modelID); ok {
		return found
	}
	if found, ok := providers.ResolveLiveModel(ctx, providerID, modelID); ok {
		return found
	}
	levels, def := roles.InferThinkingLevels(providerID, modelID)
	return types.Model{
		ID: modelID, Provider: providerID, ContextWindow: 128_000,
		ThinkingLevels: levels, DefaultThinking: def,
	}
}

// DeliversToolResultImages reports whether a provider gets an image carried by
// a tool result in front of the model. Claude, Codex, Antigravity, and Devin
// forward them in their own wire shapes. OpenCode's Chat Completions and
// Responses formats cannot put an image inside a tool result, so its adapter
// hoists them into a following user message — same outcome, different shape.
// Only the model's own image support gates delivery now.
func DeliversToolResultImages(providerID string) bool {
	switch providerID {
	case "claude", "codex", "antigravity", "devin", "opencode":
		return true
	}
	return false
}

// resolveVision maps a model without image support to the configured vision
// role model when it does support images.
func (s *Service) resolveVision(model types.Model) (types.Model, bool) {
	vm, ok := s.visionRole(model)
	if !ok || !vm.SupportsImages {
		return model, false
	}
	return vm, true
}

// visionRole resolves the configured vision role, reporting whether one is
// set at all. An id the catalog does not know is trusted on the user's word,
// with a warning so the decision is visible in logs.
func (s *Service) visionRole(model types.Model) (types.Model, bool) {
	ref := s.roleRef(roles.Vision)
	if strings.TrimSpace(ref) == "" {
		return types.Model{}, false
	}
	vm := roles.ResolveRoleModel(roles.Vision, model, ref)
	if _, ok := providers.FindModel(vm.Provider, vm.ID); !ok {
		slog.Warn("vision role resolves to an uncatalogued model; trusting its declared image support",
			"model", vm.Provider+"/"+vm.ID)
	}
	return vm, true
}

// visionLabel is the "provider/model" of the configured vision role, or "".
func (s *Service) visionLabel(model types.Model) string {
	vm, ok := s.visionRole(model)
	if !ok {
		return ""
	}
	return vm.Provider + "/" + vm.ID
}

// ReadFileToolOptions builds read_file's per-run options: direct image parts
// when the model and provider can carry them, otherwise a vision-role
// describer, otherwise the placeholder. pins pins the describer's calls to
// the run's account (decision 7); nil keeps the ordinary loader.
func (s *Service) ReadFileToolOptions(model types.Model, providerID, modelID, cwd string, pins *accountPins) tools.ReadFileOptions {
	return tools.ReadFileOptions{
		CanSeeImages: model.SupportsImages && DeliversToolResultImages(providerID),
		Describer:    s.imageDescriber(model, providerID, pins),
		RunModel:     modelID,
		VisionModel:  s.visionLabel(model),
		Cwd:          cwd,
	}
}

// imageDescriber returns a describer for an image the run would otherwise not
// see. Capability is not delivery: a model that sees user-message images still
// gets tool-result images redacted by a non-delivering adapter, so it needs a
// describer too.
func (s *Service) imageDescriber(model types.Model, providerID string, pins *accountPins) tools.ImageDescriber {
	if model.SupportsImages && DeliversToolResultImages(providerID) {
		return nil
	}
	if !settings.NewService().Load().Vision.DescribeImagesEnabled() {
		return nil
	}
	if _, ok := s.resolveVision(model); !ok {
		return nil
	}
	return &visionDescriber{s: s, fallback: model, pins: pins}
}

// visionDescriber runs the configured vision model once per image.
type visionDescriber struct {
	s        *Service
	fallback types.Model
	// pins, when set, pins the describer's calls to the run's account.
	pins *accountPins
}

func (d *visionDescriber) Describe(ctx context.Context, mime string, data []byte, hint string) (string, error) {
	vm, ok := d.s.resolveVision(d.fallback)
	if !ok {
		return "", fmt.Errorf("the configured vision role does not resolve to a model that takes images")
	}
	provider, err := d.s.Lookup(vm.Provider)
	if err != nil {
		return "", fmt.Errorf("%s/%s could not be loaded: %w", vm.Provider, vm.ID, err)
	}
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	desc, err := vision.Describe(ctx, provider, vm.ID, mime, data, hint, d.pins.forProvider(vm.Provider))
	if err != nil {
		return "", fmt.Errorf("%s/%s: %w", vm.Provider, vm.ID, err)
	}
	if strings.TrimSpace(desc) == "" {
		return "", fmt.Errorf("%s/%s returned an empty description", vm.Provider, vm.ID)
	}
	return strings.TrimSpace(desc), nil
}

// roleRef reads one configured model-role reference from settings.
func (s *Service) roleRef(role string) string {
	return settings.NewService().Load().ModelRoles[role]
}

// compactionHooks builds the per-turn context management hooks: payload
// threshold checks with model-written summaries (structural when that fails),
// and emergency recovery on context overflow.
func (s *Service) compactionHooks(sessionID string, model types.Model, systemPrompt string, defs []tools.Definition, pins *accountPins, hub *Hub) *loop.CompactionHooks {
	options := compactionOptions(model.ContextWindow)
	return &loop.CompactionHooks{
		PreTurn: func(ctx context.Context, history []any) []any {
			checkpoint := s.checkpoint(sessionID)
			working, reused := checkpoint.Apply(history)
			trustFrom := 0
			if reused {
				trustFrom = checkpoint.PrefixLen()
			} else {
				working = compaction.Expand(history)
			}
			if !reused && checkpoint.WasDropped() {
				slog.Info("compaction checkpoint dropped: history no longer matches", "session", sessionID)
			}
			if !compaction.ShouldCompact(working, trustFrom, model.ContextWindow, options, systemPrompt, defs) {
				return working
			}
			if compacted, ok := s.compactHistory(ctx, sessionID, model, systemPrompt, defs, pins, hub, history, working, checkpoint, reused, trustFrom, options); ok {
				return compacted
			}
			return working
		},
		IsOverflow: compaction.IsContextOverflowError,
		Emergency: func(history []any) ([]any, func()) {
			return s.emergencyCompact(sessionID, history, options)
		},
	}
}

// compactionOptions keeps the default sizes, scaled down for windows too small
// to hold them.
func compactionOptions(contextWindow int) compaction.Options {
	options := compaction.Options{KeepRecentTokens: 40_000, MaxCompactedTokens: 50_000}
	if contextWindow > 0 {
		options.KeepRecentTokens = min(options.KeepRecentTokens, contextWindow/3)
		options.MaxCompactedTokens = min(options.MaxCompactedTokens, contextWindow/2)
	}
	return options
}

// emergencyCompact shrinks history after the provider rejected it as too long.
// remember makes the result the checkpoint: the retry's small reported usage
// hides the real size of the full history, so later turns would not compact it
// again. It is separate so a retry that fails too does not cost the history.
func (s *Service) emergencyCompact(sessionID string, history []any, options compaction.Options) (compacted []any, remember func()) {
	checkpoint := s.checkpoint(sessionID)
	working, reused := checkpoint.Apply(history)
	if !reused {
		working = compaction.Expand(history)
	}
	shaken := compaction.ShakeConversation(working, compaction.EmergencyChars, len(working), true)
	options.KeepRecentTokens /= 2
	compacted = compaction.CompactHistory(shaken, options).CompactedMessages
	before, after := compaction.EstimateMessageTokens(working), compaction.EstimateMessageTokens(compacted)
	if after >= before {
		return compacted, nil
	}
	compacted = withCarry(compacted, s.prompts.carryForward(sessionID))
	return compacted, func() {
		checkpoint.Set(history, compacted)
		s.persistCheckpoint(sessionID, checkpoint)
		s.invalidateContextCache(sessionID)
		slog.Info("emergency compaction applied", "session", sessionID, "reused", reused,
			"messageTokensBefore", before, "messageTokensAfter", after)
	}
}

// compactHistory rewrites working into a summarized prefix, saves the checkpoint
// and announces it. history is the uncompacted conversation the checkpoint is
// keyed on. It reports false when compaction would not shrink the context.
func (s *Service) compactHistory(ctx context.Context, sessionID string, model types.Model, systemPrompt string, defs []tools.Definition, pins *accountPins, hub *Hub, history, working []any, checkpoint *compaction.Checkpoint, reused bool, trustFrom int, options compaction.Options) ([]any, bool) {
	started := time.Now()
	result := compaction.CompactHistory(working, options)
	summaryKind := "structural"
	if older := compaction.OlderThanCut(working, options); len(older) > 0 {
		if summary, ok := s.summarizeCompaction(ctx, model, older, pins); ok {
			result = compaction.CompactHistoryWithSummary(working, options, summary)
			summaryKind = "llm"
		}
	}
	// Cancelled, not failed: the fallback summary must not replace the history.
	if ctx.Err() != nil {
		return nil, false
	}
	if result.TokensAfter >= result.TokensBefore {
		return nil, false
	}
	// The frozen setup stays as it is, so only the conversation prefix is
	// rewritten. Prompt updates that the dropped messages announced are
	// restated in the opening message. The result is kept so later turns
	// append to it instead of recompacting from scratch (which would move the
	// cut every turn).
	result.CompactedMessages = withCarry(result.CompactedMessages, s.prompts.carryForward(sessionID))
	checkpoint.Set(history, result.CompactedMessages)
	s.persistCheckpoint(sessionID, checkpoint)
	s.invalidateContextCache(sessionID)
	// Before is the same provider-backed measure the Context panel uses; after
	// is an estimate until the next real turn reports the new prompt size.
	beforeEst := compaction.ContextTokens(working, trustFrom, systemPrompt, defs)
	before, after := beforeEst.Tokens, compaction.EstimatePayloadTokens(result.CompactedMessages, systemPrompt, defs).Tokens
	countSource := beforeEst.Source
	if provider, err := s.Lookup(model.Provider); err == nil {
		if counter, ok := provider.(loop.TokenCounter); ok {
			afterMessages := loop.WithSetup("", result.CompactedMessages)
			if n, ok := counter.CountTokens(ctx, loop.TurnRequest{
				Model: model.ID, SystemPrompt: systemPrompt, Messages: afterMessages,
				Tools: defs, AccountID: pins.forProvider(model.Provider),
			}); ok {
				after, countSource = n, "provider-count"
			}
		}
	}
	label := compactionLabelText
	if s.sessions != nil {
		msg := userMessageRecord(loop.UserMessage{Role: loop.RoleUser, Synthetic: true, Source: "compaction", WakeLabel: label})
		if err := s.sessions.AppendMessage(sessionID, msg); err != nil {
			slog.Warn("save compaction marker failed", "session", sessionID, "error", err)
		}
	}
	if hub != nil {
		hub.Broadcast(loop.Event{
			Kind:                 loop.EventCompaction,
			Text:                 label,
			OriginalMessageCount: result.OriginalCount,
		})
		s.broadcastContextUsage(ctx, sessionID, hub, history)
	}
	slog.Info("compaction applied", "session", sessionID, "reused", reused,
		"tokensBefore", before, "tokensAfter", after, "countSource", countSource, "messageTokensBefore", result.TokensBefore, "messageTokensAfter", result.TokensAfter,
		"messagesBefore", len(working), "messagesAfter", len(result.CompactedMessages),
		"summary", summaryKind, "tookMs", time.Since(started).Milliseconds())
	return result.CompactedMessages, true
}

// summaryTimeout bounds the whole narrative summary, which the run waits for;
// a long history takes several model calls.
const summaryTimeout = 3 * time.Minute

// summarizeCompaction produces a narrative summary with the smol role model,
// falling back to the run model; false (failure or timeout) keeps the
// structural summary. The summarizer runs under the run's pinned account.
func (s *Service) summarizeCompaction(ctx context.Context, model types.Model, history []any, pins *accountPins) (string, bool) {
	smol := roles.ResolveRoleModel(roles.Smol, model, s.roleRef(roles.Smol))
	provider, err := s.Lookup(smol.Provider)
	if err != nil {
		return "", false
	}
	ctx, cancel := context.WithTimeout(ctx, summaryTimeout)
	defer cancel()
	summary, err := compaction.SummarizeWithProvider(ctx, provider, smol.ID, history, "", pins.forProvider(smol.Provider))
	if err != nil || strings.TrimSpace(summary) == "" {
		return "", false
	}
	return strings.TrimSpace(summary), true
}

// userMessageRecord wraps a user message for storage (same canonical shape
// the loop persists it in).
func userMessageRecord(user loop.UserMessage) types.AgentMessage {
	raw, err := loop.ToProtoBytes(user)
	if err != nil {
		raw = []byte(`{"user":{"content":"unserializable message"}}`)
	}
	return types.AgentMessage{
		ID:   "msg_" + randomHex(16),
		Role: string(loop.RoleUser),
		Data: raw,
	}
}

func randomHex(n int) string {
	b := make([]byte, n)
	if _, err := rand.Read(b); err != nil {
		panic(err)
	}
	return hex.EncodeToString(b)
}
