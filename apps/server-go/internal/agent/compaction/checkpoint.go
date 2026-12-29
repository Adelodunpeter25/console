package compaction

import (
	"crypto/sha256"
	"encoding/hex"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
)

// Checkpoint keeps the result of one compaction so later turns reuse the exact
// same compacted prefix and only append new messages. Recompacting from the
// full history every turn moves the cut point each time, which rewrites the
// provider's cached prefix on every request; with a checkpoint the cache breaks
// once, when compaction happens, and stays stable until the next threshold
// crossing.
type Checkpoint struct {
	mu        sync.Mutex
	covered   int
	signature string
	prefix    []any
	dropped   bool
	resume    *Resumed
}

// Resumed heads a history that was loaded without the messages a checkpoint
// covers. It fingerprints like the messages it stands for, so it matches the
// same checkpoint as the whole history would. It never reaches a provider:
// Apply and Resolve replace it with the prefix, and Expand does so when they
// find no match.
type Resumed struct {
	// ThroughID is the last stored message it stands for.
	ThroughID string `json:"throughId"`
	// Kinds has one letter per message, as shape writes them.
	Kinds string `json:"kinds"`
	// Turns counts the user turns among them.
	Turns  int   `json:"turns"`
	Prefix []any `json:"-"`
}

func resumedHead(history []any) (Resumed, bool) {
	if len(history) == 0 {
		return Resumed{}, false
	}
	r, ok := history[0].(Resumed)
	return r, ok
}

// Expand puts the summarized prefix in place of a Resumed head.
func Expand(history []any) []any {
	r, ok := resumedHead(history)
	if !ok {
		return history
	}
	return append(append(make([]any, 0, len(r.Prefix)+len(history)-1), r.Prefix...), history[1:]...)
}

// Turns is how many user turns a Resumed head stands for.
func Turns(history []any) int {
	r, _ := resumedHead(history)
	return r.Turns
}

// size counts the stored messages a history stands for.
func size(history []any) int {
	if r, ok := resumedHead(history); ok {
		return len(r.Kinds) + len(history) - 1
	}
	return len(history)
}

// Apply returns the checkpointed prefix followed by the messages added since,
// or false when there is no checkpoint or history no longer matches what it
// covered (rewind, edit, fork); a mismatching checkpoint is dropped.
func (c *Checkpoint) Apply(history []any) ([]any, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	out, ok := c.resolveLocked(history)
	if !ok && c.prefix != nil {
		c.prefix, c.covered, c.signature, c.resume = nil, 0, "", nil
		c.dropped = true
	}
	return out, ok
}

// PrefixLen is the number of checkpointed messages at the head of a resolved
// history. Usage recorded on them predates the compaction, so it is stale.
func (c *Checkpoint) PrefixLen() int {
	c.mu.Lock()
	defer c.mu.Unlock()
	return len(c.prefix)
}

// Resolve is Apply without the destructive reset: it returns the checkpointed
// prefix on a match, or false otherwise, leaving the checkpoint intact. Read-only
// callers (the context meter) use it so they can never disable compaction.
func (c *Checkpoint) Resolve(history []any) ([]any, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.resolveLocked(history)
}

func (c *Checkpoint) resolveLocked(history []any) ([]any, bool) {
	if c.prefix == nil {
		return nil, false
	}
	// How many entries of history the checkpoint covers; a Resumed head is one
	// entry for many messages.
	entries := c.covered - (size(history) - len(history))
	if entries < 0 || len(history) < entries || shape(history[:entries]) != c.signature {
		return nil, false
	}
	out := make([]any, 0, len(c.prefix)+len(history)-entries)
	out = append(out, c.prefix...)
	return append(out, history[entries:]...), true
}

// Covered is how many messages the checkpoint replaces when it matches history,
// else 0.
func (c *Checkpoint) Covered(history []any) int {
	c.mu.Lock()
	defer c.mu.Unlock()
	if _, ok := c.resolveLocked(history); !ok {
		return 0
	}
	return c.covered
}

// Resume returns the head to load the next history behind, or false when the
// whole history has to be read.
func (c *Checkpoint) Resume() (Resumed, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.resume == nil || c.prefix == nil {
		return Resumed{}, false
	}
	r := *c.resume
	r.Prefix = c.prefix
	return r, true
}

// SetResume remembers where the covered messages end. covered must be the whole
// messages the checkpoint covers, and is refused when it is not.
func (c *Checkpoint) SetResume(throughID string, covered []any, turns int) (Resumed, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.setResumeLocked(Resumed{ThroughID: throughID, Kinds: kinds(covered), Turns: turns})
}

func (c *Checkpoint) setResumeLocked(r Resumed) (Resumed, bool) {
	if c.prefix == nil || r.ThroughID == "" || len(r.Kinds) != c.covered || shape([]any{r}) != c.signature {
		return Resumed{}, false
	}
	c.resume = &r
	return r, true
}

// WasDropped reports, once, that the last Apply discarded a checkpoint
// because history no longer matched it.
func (c *Checkpoint) WasDropped() bool {
	c.mu.Lock()
	defer c.mu.Unlock()
	was := c.dropped
	c.dropped = false
	return was
}

// Snapshot returns what a persisted checkpoint needs, or false when none is set.
func (c *Checkpoint) Snapshot() (covered int, signature string, prefix []any, ok bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.prefix == nil {
		return 0, "", nil, false
	}
	return c.covered, c.signature, append([]any{}, c.prefix...), true
}

// Restore loads a persisted checkpoint. Apply still verifies it against the
// session's history before using it. A resume saved for another compaction, as
// an older server version can leave behind, is ignored.
func (c *Checkpoint) Restore(covered int, signature string, prefix []any, resume *Resumed) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.covered, c.signature, c.prefix, c.resume = covered, signature, append([]any{}, prefix...), nil
	if resume != nil {
		c.setResumeLocked(*resume)
	}
}

// Set records that compacted replaces all of history.
func (c *Checkpoint) Set(history, compacted []any) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.prefix = append([]any{}, compacted...)
	c.covered = size(history)
	c.signature = shape(history)
	c.resume = nil
}

// shape fingerprints the structure of a history: only the message kinds, not
// their content. Callers pass different representations of the same history
// (raw storage, materialized with context-file refs, image-stripped), so a
// content hash would spuriously mismatch. Structural changes — rewind, fork,
// edit that adds/removes/reorders messages — still change the fingerprint.
// A content-only edit of an old message keeps the checkpoint; that is fine, the
// compacted summary stays valid until the next structural reset.
func shape(history []any) string {
	h := sha256.New()
	for _, kind := range []byte(kinds(history)) {
		h.Write([]byte{kind, 0})
	}
	return hex.EncodeToString(h.Sum(nil))
}

func kinds(history []any) string {
	out := make([]byte, 0, len(history))
	for _, m := range history {
		switch m := m.(type) {
		case Resumed:
			out = append(out, m.Kinds...)
		case loop.UserMessage, *loop.UserMessage:
			out = append(out, 'u')
		case loop.AssistantMessage, *loop.AssistantMessage:
			out = append(out, 'a')
		case loop.ToolResultMessage, *loop.ToolResultMessage:
			out = append(out, 't')
		default:
			out = append(out, '?')
		}
	}
	return string(out)
}
