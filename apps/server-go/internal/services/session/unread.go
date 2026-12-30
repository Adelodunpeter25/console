// Unread state: a chat is unread when a run finished or stopped to ask the
// user something after any client last showed the chat.
package session

import (
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// IsUnread is the one definition of unread, derived from the two timestamps.
// A chat with no recorded activity is never unread, so rows from before the
// columns existed stay quiet after an upgrade. A running chat shows its
// spinner and a settled chat is filed away, so neither is unread. A temporary
// session reports to the one that started it, not to the user.
func IsUnread(h types.SessionHeader) bool {
	if h.LastActivityAt == nil || h.SettledAt != nil || h.Status == "working" || h.Temporary || IsSnoozed(h) {
		return false
	}
	return h.LastReadAt == nil || *h.LastActivityAt > *h.LastReadAt
}

// IsSnoozed reports whether the chat is inside its snooze window. The column
// may hold a deadline that has passed (the sweep has not run yet, or the
// server was down past it); only a future deadline counts, so expiry needs
// no stampede to take effect.
func IsSnoozed(h types.SessionHeader) bool {
	return h.SnoozedUntil != nil && *h.SnoozedUntil > utils.NowMillis()
}

// FinishRun settles a run that finished or needs the user: it sets the status
// and last_activity_at in one write, so a reader never sees the chat settled
// but not yet unread. updated_at moves like UpdateStatus, since it orders the
// sidebar.
func (s *Service) FinishRun(sessionID, status string) error {
	now := utils.NowMillis()
	_, err := s.manager.Global().Exec(
		`UPDATE sessions SET status = ?, updated_at = ?, last_activity_at = ? WHERE id = ?`,
		status, now, now, sessionID)
	if err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return nil
}

// MarkRead records that a client showed the chat. A lingering needs_attention
// with no run behind it (an errored run, or a crash during a question) is
// cleared here: the user has now seen it, which is exactly what
// settle-on-read deliberately waits for. Reports whether the id is known.
func (s *Service) MarkRead(sessionID string) (bool, error) {
	now := utils.NowMillis()
	clearAttention := 1
	if s.isBusy != nil && s.isBusy(sessionID) {
		clearAttention = 0
	}
	// last_read_at must not fall behind last_activity_at set in the same
	// millisecond, or a just-finished chat would read as unread right after
	// being read. One statement, so the read and the attention clear land together.
	res, err := s.manager.Global().Exec(
		`UPDATE sessions SET
			last_read_at = MAX(?, COALESCE(last_activity_at, 0)),
			status = CASE WHEN ? = 1 AND status = 'needs_attention' THEN 'done' ELSE status END
		 WHERE id = ?`,
		now, clearAttention, sessionID)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n == 0 {
		return false, nil
	}
	s.publishUpdated(sessionID)
	return true, nil
}

// MarkUnread makes a read chat unread again. It refuses a chat with a run in
// flight (it shows the spinner) and a settled one (it is filed away), via
// ErrSessionBusy and ErrSessionSettled. Activity is moved forward instead of
// clearing last_read_at, because a chat that has never run has no activity
// time to compare against.
func (s *Service) MarkUnread(sessionID string) (bool, error) {
	if s.isBusy != nil && s.isBusy(sessionID) {
		return false, ErrSessionBusy
	}
	res, err := s.manager.Global().Exec(
		`UPDATE sessions SET last_activity_at = MAX(?, COALESCE(last_read_at, 0) + 1)
		 WHERE id = ? AND settled_at IS NULL AND (snoozed_until IS NULL OR snoozed_until <= ?)`,
		utils.NowMillis(), sessionID, utils.NowMillis())
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		s.publishUpdated(sessionID)
		return true, nil
	}
	var settled bool
	if err := s.manager.Global().QueryRow(
		`SELECT settled_at IS NOT NULL FROM sessions WHERE id = ?`, sessionID,
	).Scan(&settled); err != nil {
		return false, nil
	}
	if settled {
		return false, ErrSessionSettled
	}
	return false, nil
}
