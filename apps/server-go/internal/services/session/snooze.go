// Snooze state: a chat sits in the Snoozed section, quiet, until its deadline
// passes or a prompt is sent to it. Snoozed and settled are mutually
// exclusive. A running chat may be snoozed too: the run keeps going, the
// chat just stays quiet (no unread, no banners) until the deadline passes
// or a prompt is sent. Snoozed outranks running in presentation, so a
// snoozed running chat reads as snoozed, never as working.
package session

import (
	"errors"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// ErrSessionSnoozed refuses marking a snoozed chat unread: it is quiet by
// design until the deadline. The routes layer maps it to 409.
var ErrSessionSnoozed = errors.New("session is snoozed")

// ErrSnoozeInPast refuses a snooze deadline that is not in the future.
var ErrSnoozeInPast = errors.New("snooze time must be in the future")

// Snooze parks the session until the given epoch-millis deadline. It refuses
// a settled one (settle and snooze are exclusive) and a deadline in the past.
// updated_at does not move: snoozing is not activity, so the chat keeps its
// place when it wakes.
func (s *Service) Snooze(sessionID string, until int64) (bool, error) {
	if until <= utils.NowMillis() {
		return false, ErrSnoozeInPast
	}
	res, err := s.manager.Global().Exec(
		`UPDATE sessions SET snoozed_until = ?, settled_at = NULL, pinned_at = NULL
			 WHERE id = ? AND deleted_at IS NULL AND settled_at IS NULL`,
		until, sessionID)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		s.publishUpdated(sessionID)
		return true, nil
	}
	// The update missed: the id is unknown, deleted, or settled. Only the
	// settled case is the caller's to fix by unsetting first.
	var settled bool
	if err := s.manager.Global().QueryRow(
		`SELECT settled_at IS NOT NULL FROM sessions WHERE id = ? AND deleted_at IS NULL`, sessionID,
	).Scan(&settled); err == nil && settled {
		return false, ErrSessionSettled
	}
	return false, nil
}

// Unsnooze clears the deadline. Idempotent: a chat that is not snoozed is
// still reported known.
func (s *Service) Unsnooze(sessionID string) (bool, error) {
	res, err := s.manager.Global().Exec(
		`UPDATE sessions SET auto_settle_from = CASE WHEN snoozed_until IS NULL THEN auto_settle_from ELSE ? END, snoozed_until = NULL
			 WHERE id = ? AND deleted_at IS NULL`,
		utils.NowMillis(), sessionID)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		s.publishUpdated(sessionID)
	}
	return n > 0, nil
}

// ExpiredSnoozes lists ids whose deadline has passed, oldest first. The wake
// sweep clears each one, announces it if it finished unseen, and publishes
// the move back to its project section.
func (s *Service) ExpiredSnoozes() ([]string, error) {
	rows, err := s.manager.Global().Query(
		`SELECT id FROM sessions
			 WHERE snoozed_until IS NOT NULL AND snoozed_until <= ? AND deleted_at IS NULL
			 ORDER BY snoozed_until ASC`,
		utils.NowMillis())
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := make([]string, 0)
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			return nil, err
		}
		out = append(out, id)
	}
	return out, rows.Err()
}
