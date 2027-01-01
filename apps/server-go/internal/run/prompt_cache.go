// Per-session system prompt cache (docs/plan/harness-token-efficiency.md,
// Task 2.2). The prompt is built once per session and reused on every
// turn so the provider's prompt cache stays warm: rebuilding it each turn
// would invalidate the cached prefix. The prompt holds only session-stable
// facts (no date, no git branch — the model looks those up when needed), so
// it is rebuilt only when cwd or model changes, or after compaction. The
// session's setup text is frozen with it: whatever changes later (mode,
// finished background work, newly enabled capabilities) rides at the request
// tail instead, so the cached prefix stays byte-identical. In memory only: a server restart rebuilds it once.
package run

import (
	"fmt"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"maps"
	"slices"
	"strings"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/systemprompt"
)

// The model is not part of the key: it rides in the request tail, so a model
// switch does not rebuild the prompt and rewrite the cached prefix.
type promptKey struct {
	cwd string
}

type cachedPrompt struct {
	key    promptKey
	result systemprompt.Result
	// setup is the frozen setup text and setupCaps the capabilities whose
	// references it contains; setupSet is false until built.
	setup     string
	setupCaps []string
	setupSet  bool
	// sent is each setup section as the model last saw it: the frozen setup
	// plus any update messages since.
	sent  map[string]string
	base  map[string]string
	saved string
	// announced are the capabilities enabled after setup froze whose reference
	// has already been handed to the model once.
	announced []string
}

// promptState is the part of a session's prompt that must survive a restart:
// rebuilding it from disk would pick up edits made meanwhile and rewrite the
// cached prefix.
type promptState struct {
	Cwd       string            `json:"cwd"`
	Stable    string            `json:"stable"`
	Setup     string            `json:"setup"`
	Caps      []string          `json:"caps"`
	Sent      map[string]string `json:"sent"`
	Base      map[string]string `json:"base"`
	Announced []string          `json:"announced,omitempty"`
}

type promptCache struct {
	mu      sync.Mutex
	entries map[string]cachedPrompt
}

// get returns the session's cached prompt, building it when missing or
// when cwd/model/mode differ from the cached build. built reports that it was
// just built from disk.
func (c *promptCache) get(sessionID string, opts systemprompt.BuildOptions) (result systemprompt.Result, built bool) {
	key := promptKey{cwd: opts.Cwd}
	c.mu.Lock()
	defer c.mu.Unlock()
	if entry, ok := c.entries[sessionID]; ok && entry.key == key {
		return entry.result, false
	}
	result = systemprompt.BuildSystemPrompt(opts)
	if c.entries == nil {
		c.entries = map[string]cachedPrompt{}
	}
	c.entries[sessionID] = cachedPrompt{key: key, result: result, sent: setupSections(result), base: setupSections(result)}
	return result, true
}

func setupSections(r systemprompt.Result) map[string]string {
	out := map[string]string{}
	for _, s := range r.Sections {
		if s.Setup {
			out[s.Name] = s.Content
		}
	}
	return out
}

// diffSetup rebuilds the prompt sections from disk and returns what changed
// since the model last saw them, as update text for the next user message. The
// frozen setup is left alone, so the cached prefix is never rewritten: a
// changed rule, skill or AGENTS.md reaches the model as an addition at the end
// of the conversation instead. extra holds sections that are not part of the
// prompt itself and only ever reach the model this way. built is a prompt just
// built from disk for opts, which saves building it again; nil builds it.
func (c *promptCache) diffSetup(sessionID string, opts systemprompt.BuildOptions, extra map[string]string, built *systemprompt.Result) string {
	if built == nil {
		result := systemprompt.BuildSystemPrompt(opts)
		built = &result
	}
	fresh := setupSections(*built)
	maps.Copy(fresh, extra)
	c.mu.Lock()
	defer c.mu.Unlock()
	entry, ok := c.entries[sessionID]
	if !ok {
		return ""
	}
	names := make([]string, 0, len(fresh)+len(entry.sent))
	for n := range fresh {
		names = append(names, n)
	}
	for n := range entry.sent {
		if _, ok := fresh[n]; !ok {
			names = append(names, n)
		}
	}
	slices.Sort(names)
	var parts []string
	for _, n := range names {
		cur, now := fresh[n]
		prev, had := entry.sent[n]
		switch {
		case now && !had:
			parts = append(parts, fmt.Sprintf("Added system prompt section %q:\n\n%s", n, cur))
		case now && prev != cur:
			parts = append(parts, describeChange(n, prev, cur))
		case !now && had:
			parts = append(parts, fmt.Sprintf("Removed system prompt section %q (it began: %q). Disregard everything it said.", n, firstLine(prev)))
		}
	}
	entry.sent = fresh
	c.entries[sessionID] = entry
	return strings.Join(parts, "\n\n")
}

// frozenSetup returns the session's setup text and the capabilities it
// contains. It is built once and reused byte-for-byte until the prompt is
// forgotten (cwd change, compaction). Capabilities enabled later are not added
// here; they ride in the request tail.
func (c *promptCache) frozenSetup(sessionID string, caps []string, build func() string) (string, []string) {
	c.mu.Lock()
	defer c.mu.Unlock()
	entry, ok := c.entries[sessionID]
	if !ok {
		return build(), caps
	}
	if !entry.setupSet {
		entry.setup, entry.setupCaps, entry.setupSet = build(), slices.Clone(caps), true
		c.entries[sessionID] = entry
	}
	return entry.setup, entry.setupCaps
}

// unannounced returns the enabled capabilities that are neither in the frozen
// setup nor already announced, and marks them announced. Each is handed to the
// model once, on a user message, instead of on every request.
func (c *promptCache) unannounced(sessionID string, enabled []Capability) []Capability {
	c.mu.Lock()
	defer c.mu.Unlock()
	entry, ok := c.entries[sessionID]
	if !ok {
		return nil
	}
	var out []Capability
	for _, cp := range enabled {
		if !slices.Contains(entry.setupCaps, cp.Name) && !slices.Contains(entry.announced, cp.Name) {
			out = append(out, cp)
			entry.announced = append(entry.announced, cp.Name)
		}
	}
	c.entries[sessionID] = entry
	return out
}

func (c *promptCache) has(sessionID string) bool {
	c.mu.Lock()
	defer c.mu.Unlock()
	_, ok := c.entries[sessionID]
	return ok
}

// restore re-creates a session's prompt from saved state. The prompt is built
// from disk, then the frozen parts are replaced by what the provider has cached.
// It reports whether it did.
func (c *promptCache) restore(sessionID string, opts systemprompt.BuildOptions, st promptState) bool {
	if st.Cwd != opts.Cwd || st.Setup == "" {
		return false
	}
	result := systemprompt.BuildSystemPrompt(opts)
	result.StableSystem = st.Stable
	c.mu.Lock()
	defer c.mu.Unlock()
	if _, ok := c.entries[sessionID]; ok {
		return false
	}
	if c.entries == nil {
		c.entries = map[string]cachedPrompt{}
	}
	c.entries[sessionID] = cachedPrompt{
		key: promptKey{cwd: opts.Cwd}, result: result,
		setup: st.Setup, setupCaps: st.Caps, setupSet: true, sent: st.Sent, base: st.Base, announced: st.Announced,
	}
	return true
}

// snapshot returns the state to save, or false when it is unchanged since the
// last save.
func (c *promptCache) snapshot(sessionID string) (string, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	entry, ok := c.entries[sessionID]
	if !ok || !entry.setupSet {
		return "", false
	}
	raw, err := json.Marshal(promptState{
		Cwd: entry.key.cwd, Stable: entry.result.StableSystem, Setup: entry.setup,
		Caps: entry.setupCaps, Sent: entry.sent, Base: entry.base, Announced: entry.announced,
	})
	if err != nil || string(raw) == entry.saved {
		return "", false
	}
	entry.saved = string(raw)
	c.entries[sessionID] = entry
	return entry.saved, true
}

// listSections are one entry per line, so a change can be reported as the
// lines added and removed rather than the whole list again.
var listSections = map[string]bool{"skills": true, "domain-rules": true, "servers": true}

func describeChange(name, prev, cur string) string {
	if !listSections[name] {
		return fmt.Sprintf("Updated system prompt section %q. This replaces the earlier version:\n\n%s", name, cur)
	}
	before, after := strings.Split(prev, "\n"), strings.Split(cur, "\n")
	var added, removed []string
	for _, l := range after {
		if !slices.Contains(before, l) {
			added = append(added, l)
		}
	}
	for _, l := range before {
		if !slices.Contains(after, l) {
			removed = append(removed, l)
		}
	}
	out := fmt.Sprintf("Updated system prompt section %q.", name)
	if len(removed) > 0 {
		out += "\nNo longer present:\n" + strings.Join(removed, "\n")
	}
	if len(added) > 0 {
		out += "\nNow present:\n" + strings.Join(added, "\n")
	}
	return out
}

func firstLine(s string) string {
	line, _, _ := strings.Cut(strings.TrimSpace(s), "\n")
	return line
}

// carryForward restates every section that differs from the frozen setup, in
// full. Compaction folds the update messages that announced those changes into
// a summary, so without this the model would lose them. Empty when nothing
// changed.
func (c *promptCache) carryForward(sessionID string) string {
	c.mu.Lock()
	defer c.mu.Unlock()
	entry, ok := c.entries[sessionID]
	if !ok {
		return ""
	}
	names := make([]string, 0, len(entry.sent)+len(entry.base))
	for n := range entry.sent {
		names = append(names, n)
	}
	for n := range entry.base {
		if _, ok := entry.sent[n]; !ok {
			names = append(names, n)
		}
	}
	slices.Sort(names)
	var parts []string
	for _, n := range names {
		cur, now := entry.sent[n]
		base := entry.base[n]
		switch {
		case now && cur != base:
			parts = append(parts, fmt.Sprintf("Section %q:\n\n%s", n, cur))
		case !now && base != "":
			parts = append(parts, fmt.Sprintf("Section %q was removed; disregard what the original setup said in it.", n))
		}
	}
	if len(parts) == 0 {
		return ""
	}
	return compaction.CarryMarker + "\n\n" + strings.Join(parts, "\n\n")
}

// withCarry adds the carried-forward sections after the opening message's text.
// It sits after the summary header, so the message is still recognised as a
// summary, and replaces any carry block from an earlier compaction.
func withCarry(messages []any, carry string) []any {
	if carry == "" || len(messages) == 0 {
		return messages
	}
	block := loop.TailText(carry)
	open := "<context>\n" + compaction.CarryMarker
	attach := func(u loop.UserMessage) loop.UserMessage {
		if i := strings.Index(u.Content, "\n\n"+open); i >= 0 {
			u.Content = u.Content[:i]
		}
		u.Content += "\n\n" + block
		return u
	}
	out := append([]any(nil), messages...)
	switch u := out[0].(type) {
	case loop.UserMessage:
		out[0] = attach(u)
	case *loop.UserMessage:
		if u == nil {
			return messages
		}
		out[0] = attach(*u)
	default:
		return append([]any{loop.UserMessage{Role: loop.RoleUser, Content: block}}, out...)
	}
	return out
}

// forget drops the session's prompt so the next run rebuilds it.
func (c *promptCache) forget(sessionID string) {
	c.mu.Lock()
	delete(c.entries, sessionID)
	c.mu.Unlock()
}

// sessionPrompt returns the session's prompt, restoring the saved one first
// after a restart so the cached prefix is reproduced byte for byte.
func (s *Service) sessionPrompt(sessionID string, opts systemprompt.BuildOptions) systemprompt.Result {
	prompt, _ := s.loadSessionPrompt(sessionID, opts)
	return prompt
}

// loadSessionPrompt is sessionPrompt that also reports whether the prompt was
// just built from disk, so its sections are current.
func (s *Service) loadSessionPrompt(sessionID string, opts systemprompt.BuildOptions) (systemprompt.Result, bool) {
	s.touchChat(sessionID)
	if s.sessions != nil && !s.prompts.has(sessionID) {
		if raw, err := s.sessions.LoadPrompt(sessionID); err == nil && raw != "" {
			var st promptState
			if json.Unmarshal([]byte(raw), &st) == nil && s.prompts.restore(sessionID, opts, st) {
				prompt, _ := s.prompts.get(sessionID, opts)
				return prompt, true
			}
		}
	}
	return s.prompts.get(sessionID, opts)
}

func (s *Service) savePrompt(sessionID string) {
	if s.sessions == nil {
		return
	}
	if state, changed := s.prompts.snapshot(sessionID); changed {
		if err := s.sessions.SavePrompt(sessionID, state); err != nil {
			slog.Warn("save system prompt failed", "session", sessionID, "error", err)
		}
	}
}
