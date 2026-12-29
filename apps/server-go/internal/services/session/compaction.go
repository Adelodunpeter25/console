// Compaction checkpoint: the compacted prefix of a long session, kept in its
// own database so a server restart reuses it instead of summarizing again.
package session

import (
	"database/sql"
	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// StoredCompaction is one session's saved compaction. Prefix holds the
// compacted messages in their canonical stored form, one entry per message.
type StoredCompaction struct {
	Covered   int
	Signature string
	Prefix    []string
	// Resume is where the covered messages end, as JSON; "" until known.
	Resume string
}

// SaveCompaction replaces the session's saved compaction.
func (s *Service) SaveCompaction(sessionID string, c StoredCompaction) error {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return err
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}
	raw, err := json.Marshal(c.Prefix)
	if err != nil {
		return err
	}
	_, err = conn.Exec(
		`INSERT INTO session_compaction (id, covered, signature, prefix, created_at) VALUES (1, ?, ?, ?, ?)
		 ON CONFLICT(id) DO UPDATE SET covered = excluded.covered, signature = excluded.signature,
		 prefix = excluded.prefix, created_at = excluded.created_at, resume = NULL`,
		c.Covered, c.Signature, string(raw), utils.NowMillis())
	return err
}

// SaveCompactionResume records where the covered messages end, unless another
// compaction has replaced the one with this signature.
func (s *Service) SaveCompactionResume(sessionID, signature, resume string) error {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return err
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}
	_, err = conn.Exec(`UPDATE session_compaction SET resume = ? WHERE id = 1 AND signature = ?`, resume, signature)
	return err
}

// LoadCompaction returns the saved compaction, or nil when there is none.
func (s *Service) LoadCompaction(sessionID string) (*StoredCompaction, error) {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return nil, err
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return nil, err
	}
	var c StoredCompaction
	var raw string
	if err := conn.QueryRow(`SELECT covered, signature, prefix, COALESCE(resume, '') FROM session_compaction WHERE id = 1`).Scan(&c.Covered, &c.Signature, &raw, &c.Resume); err != nil {
		if err == sql.ErrNoRows {
			return nil, nil
		}
		return nil, err
	}
	if err := json.Unmarshal([]byte(raw), &c.Prefix); err != nil {
		return nil, nil
	}
	return &c, nil
}
