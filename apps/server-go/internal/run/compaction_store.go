package run

import (
	"log/slog"
	"sync"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
)

type compactionStore struct {
	mu      sync.Mutex
	entries map[string]*compaction.Checkpoint
}

func (c *compactionStore) forget(sessionID string) {
	c.mu.Lock()
	delete(c.entries, sessionID)
	c.mu.Unlock()
}

// checkpoint returns the session's checkpoint. On first use after a restart it
// is loaded from the session's database, so a compacted session does not pay
// for summarizing again; Apply still verifies it against the history.
func (s *Service) checkpoint(sessionID string) *compaction.Checkpoint {
	c := &s.compactions
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.entries == nil {
		c.entries = map[string]*compaction.Checkpoint{}
	}
	if cp, ok := c.entries[sessionID]; ok {
		return cp
	}
	cp := &compaction.Checkpoint{}
	if s.sessions != nil {
		if stored, err := s.sessions.LoadCompaction(sessionID); err != nil {
			slog.Warn("load compaction checkpoint failed", "session", sessionID, "error", err)
		} else if stored != nil {
			if prefix, ok := decodePrefix(stored.Prefix); ok {
				var resume *compaction.Resumed
				if stored.Resume != "" {
					_ = json.Unmarshal([]byte(stored.Resume), &resume)
				}
				cp.Restore(stored.Covered, stored.Signature, prefix, resume)
			}
		}
	}
	c.entries[sessionID] = cp
	return cp
}

// persistCheckpoint saves the session's checkpoint so it survives a restart.
func (s *Service) persistCheckpoint(sessionID string, cp *compaction.Checkpoint) {
	if s.sessions == nil {
		return
	}
	covered, signature, prefix, ok := cp.Snapshot()
	if !ok {
		return
	}
	encoded := make([]string, 0, len(prefix))
	for _, m := range prefix {
		raw, err := loop.ToProtoBytes(m)
		if err != nil {
			slog.Warn("encode compaction checkpoint failed", "session", sessionID, "error", err)
			return
		}
		encoded = append(encoded, string(raw))
	}
	if err := s.sessions.SaveCompaction(sessionID, session.StoredCompaction{Covered: covered, Signature: signature, Prefix: encoded}); err != nil {
		slog.Warn("save compaction checkpoint failed", "session", sessionID, "error", err)
	}
}

func decodePrefix(encoded []string) ([]any, bool) {
	out := make([]any, 0, len(encoded))
	for _, raw := range encoded {
		msg, err := loop.MessageFromProtoBytes([]byte(raw))
		if err != nil {
			return nil, false
		}
		out = append(out, msg)
	}
	return out, len(out) > 0
}
