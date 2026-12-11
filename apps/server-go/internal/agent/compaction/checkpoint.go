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
}

// Apply returns the checkpointed prefix followed by the messages added since,
// or false when there is no checkpoint or history no longer matches what it
// covered (rewind, edit, fork); a mismatching checkpoint is dropped.
func (c *Checkpoint) Apply(history []any) ([]any, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	out, ok := c.resolveLocked(history)
	if !ok && c.prefix != nil {
		c.prefix, c.covered, c.signature = nil, 0, ""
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
	if len(history) < c.covered || shape(history[:c.covered]) != c.signature {
		return nil, false
	}
	out := make([]any, 0, len(c.prefix)+len(history)-c.covered)
	out = append(out, c.prefix...)
	return append(out, history[c.covered:]...), true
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
// session's history before using it.
func (c *Checkpoint) Restore(covered int, signature string, prefix []any) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.covered, c.signature, c.prefix = covered, signature, append([]any{}, prefix...)
}

// Set records that compacted replaces all of history.
func (c *Checkpoint) Set(history, compacted []any) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.prefix = append([]any{}, compacted...)
	c.covered = len(history)
	c.signature = shape(history)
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
	for _, m := range history {
		switch m.(type) {
		case loop.UserMessage, *loop.UserMessage:
			h.Write([]byte("u\x00"))
		case loop.AssistantMessage, *loop.AssistantMessage:
			h.Write([]byte("a\x00"))
		case loop.ToolResultMessage, *loop.ToolResultMessage:
			h.Write([]byte("t\x00"))
		default:
			h.Write([]byte("?\x00"))
		}
	}
	return hex.EncodeToString(h.Sum(nil))
}
