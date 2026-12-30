// Temporary sessions: hidden from every list, and deleted once the session that
// started them has read their report.
package session

import (
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// SpentSession is a temporary session that nobody needs any more.
type SpentSession struct {
	ID        string
	UpdatedAt int64
}

// SpentSessions lists the temporary sessions whose reports have all been read,
// or whose starter was deleted. One without any run counts only after an hour,
// since it may just be starting.
func (s *Service) SpentSessions() ([]SpentSession, error) {
	rows, err := s.manager.Global().Query(`
		SELECT id, updated_at FROM sessions t
		WHERE temporary = 1 AND (
			deleted_at IS NOT NULL
			OR NOT EXISTS (SELECT 1 FROM sessions p WHERE p.id = t.parent_session_id AND p.deleted_at IS NULL)
			OR CASE WHEN EXISTS (SELECT 1 FROM session_child_runs r WHERE r.child_session_id = t.id)
				THEN NOT EXISTS (
					SELECT 1 FROM session_child_runs r
					WHERE r.child_session_id = t.id AND (r.ended_at IS NULL OR r.delivered_at IS NULL))
				ELSE updated_at <= ? END)`,
		utils.NowMillis()-time.Hour.Milliseconds())
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []SpentSession
	for rows.Next() {
		var spent SpentSession
		if err := rows.Scan(&spent.ID, &spent.UpdatedAt); err != nil {
			return nil, err
		}
		out = append(out, spent)
	}
	return out, rows.Err()
}

// TemporaryChildren lists the temporary sessions that parentID started.
func (s *Service) TemporaryChildren(parentID string) ([]string, error) {
	rows, err := s.manager.Global().Query(
		`SELECT id FROM sessions WHERE parent_session_id = ? AND temporary = 1`, parentID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []string
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			return nil, err
		}
		out = append(out, id)
	}
	return out, rows.Err()
}

// ReportQuietly leaves what the child still has to report for the parent's next
// turn instead of waking it.
func (s *Service) ReportQuietly(childID string) error {
	_, err := s.manager.Global().Exec(
		`UPDATE session_child_runs SET started_by = ? WHERE child_session_id = ? AND delivered_at IS NULL`,
		StartedByUser, childID)
	return err
}
