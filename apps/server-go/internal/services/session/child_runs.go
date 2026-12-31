// Runs of sessions that another session started. Each run has a row from its
// start until its parent has read how it ended, so a report survives a restart.
package session

import (
	"database/sql"
	"errors"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// How a child run stands. A run that is waiting has ended without an answer from
// the user; the run their answer starts takes its row over.
const (
	ChildRunning     = "running"
	ChildWaiting     = "waiting"
	ChildFinished    = "finished"
	ChildFailed      = "failed"
	ChildStopped     = "stopped"
	ChildInterrupted = "interrupted"
)

// Who started a child run. The report of a run the user started does not wake
// the parent: they are in the child already.
const (
	StartedByUser    = "user"
	StartedBySession = "session"
	StartedByEvent   = "event"
	StartedByWake    = "wake"
)

// MaxAutoWakes is how often reports may wake a session after the user's last
// message there. Later reports are read with their next message.
const MaxAutoWakes = 50

// ChildReport is an ended child run its parent has not read.
type ChildReport struct {
	RunID, ChildID, Title, State, Summary string
	Pilot                                 bool
	// Project is the name of the child's project when that is not the parent's.
	Project string
}

// ChildRun is a child run that has not ended.
type ChildRun struct {
	RunID, ChildID, ParentID string
}

func launchRunID(childID string) string { return "launch_" + childID }

// StartChildLaunch records a child whose folder is still being made, so its
// parent hears about it even when no run ever starts.
func (s *Service) StartChildLaunch(childID, parentID string) error {
	return s.StartChildRun(childID, parentID, launchRunID(childID), StartedBySession)
}

// StartChildRun records a run of childID. It takes over from a launch, or from a
// run that ended waiting for the user, along with who had started that.
func (s *Service) StartChildRun(childID, parentID, runID, startedBy string) error {
	tx, err := s.manager.Global().Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	const earlier = `FROM session_child_runs WHERE child_session_id = ? AND (state = ? OR (state = ? AND run_id = ?))`
	args := []any{childID, ChildWaiting, ChildRunning, launchRunID(childID)}
	var before string
	if err := tx.QueryRow(`SELECT started_by `+earlier+` LIMIT 1`, args...).Scan(&before); err != nil && !errors.Is(err, sql.ErrNoRows) {
		return err
	}
	if before != "" && (before != StartedByUser || startedBy == StartedByWake) {
		startedBy = before
	}
	if _, err := tx.Exec(`DELETE `+earlier, args...); err != nil {
		return err
	}
	// A parent that was deleted for good is owed nothing.
	if _, err := tx.Exec(`
		INSERT INTO session_child_runs (run_id, child_session_id, parent_session_id, started_by, state, started_at)
		SELECT ?, ?, id, ?, ?, ? FROM sessions WHERE id = ?`,
		runID, childID, startedBy, ChildRunning, utils.NowMillis(), parentID); err != nil {
		return err
	}
	return tx.Commit()
}

// ChildRunParent is the parent that is owed a report of a running child run, or
// "" when nobody is.
func (s *Service) ChildRunParent(runID string) (string, error) {
	var parent string
	err := s.manager.Global().QueryRow(
		`SELECT parent_session_id FROM session_child_runs WHERE run_id = ? AND state = ?`, runID, ChildRunning).Scan(&parent)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}
	return parent, err
}

// ReportQuietly leaves what the child still has to report for the parent's next
// turn instead of waking it.
func (s *Service) ReportQuietly(childID string) error {
	_, err := s.manager.Global().Exec(
		`UPDATE session_child_runs SET started_by = ? WHERE child_session_id = ? AND delivered_at IS NULL`,
		StartedByUser, childID)
	return err
}

// ReportChildRun makes a run the user started wake the parent after all, because
// it went on to a turn that was not theirs.
func (s *Service) ReportChildRun(runID string) error {
	_, err := s.manager.Global().Exec(
		`UPDATE session_child_runs SET started_by = ? WHERE run_id = ? AND started_by = ? AND state = ?`,
		StartedBySession, runID, StartedByUser, ChildRunning)
	return err
}

// EndChildRun records how a run ended. Only the first call counts.
func (s *Service) EndChildRun(runID, state, summary string) error {
	var ended any = utils.NowMillis()
	if state == ChildWaiting {
		ended = nil
	}
	_, err := s.manager.Global().Exec(
		`UPDATE session_child_runs SET state = ?, summary = ?, ended_at = ? WHERE run_id = ? AND state IN (?, ?)`,
		state, nullString(summary), ended, runID, ChildRunning, ChildWaiting)
	return err
}

// EndChildLaunch records that a child's folder could not be made, and returns
// the parent to tell, or "".
func (s *Service) EndChildLaunch(childID, failure string) (string, error) {
	parent, err := s.ChildRunParent(launchRunID(childID))
	if err != nil || parent == "" {
		return "", err
	}
	return parent, s.EndChildRun(launchRunID(childID), ChildFailed, failure)
}

// DropWakeRun forgets a run that woke for nothing.
func (s *Service) DropWakeRun(runID string) error {
	_, err := s.manager.Global().Exec(
		`DELETE FROM session_child_runs WHERE run_id = ? AND started_by = ?`, runID, StartedByWake)
	return err
}

// ChildRunsIn lists the child runs in the given state.
func (s *Service) ChildRunsIn(state string) ([]ChildRun, error) {
	return s.childRuns(`state = ?`, state)
}

// WaitingChildRun returns the child's run that waits for the user, or nil.
func (s *Service) WaitingChildRun(childID string) (*ChildRun, error) {
	runs, err := s.childRuns(`child_session_id = ? AND state = ?`, childID, ChildWaiting)
	if err != nil || len(runs) == 0 {
		return nil, err
	}
	return &runs[0], nil
}

func (s *Service) childRuns(where string, args ...any) ([]ChildRun, error) {
	rows, err := s.manager.Global().Query(
		`SELECT run_id, child_session_id, parent_session_id FROM session_child_runs WHERE `+where, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []ChildRun
	for rows.Next() {
		var run ChildRun
		if err := rows.Scan(&run.RunID, &run.ChildID, &run.ParentID); err != nil {
			return nil, err
		}
		out = append(out, run)
	}
	return out, rows.Err()
}

// OwedReports lists what a parent has not read yet, oldest first.
func (s *Service) OwedReports(parentID string) ([]ChildReport, error) {
	rows, err := s.manager.Global().Query(`
		SELECT r.run_id, r.child_session_id, COALESCE(c.title, ''), r.state, COALESCE(r.summary, ''), COALESCE(c.pilot, 0),
			CASE WHEN c.project_id IS NOT p.project_id THEN COALESCE(o.name, '') ELSE '' END
		FROM session_child_runs r LEFT JOIN sessions c ON c.id = r.child_session_id
			LEFT JOIN sessions p ON p.id = r.parent_session_id LEFT JOIN projects o ON o.id = c.project_id
		WHERE r.parent_session_id = ? AND r.delivered_at IS NULL AND r.ended_at IS NOT NULL
		ORDER BY r.ended_at`, parentID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []ChildReport
	for rows.Next() {
		var report ChildReport
		if err := rows.Scan(&report.RunID, &report.ChildID, &report.Title, &report.State, &report.Summary, &report.Pilot, &report.Project); err != nil {
			return nil, err
		}
		out = append(out, report)
	}
	return out, rows.Err()
}

// ReportsDelivered marks reports as read by their parent.
func (s *Service) ReportsDelivered(runIDs []string) error {
	if len(runIDs) == 0 {
		return nil
	}
	args := []any{utils.NowMillis()}
	for _, id := range runIDs {
		args = append(args, id)
	}
	_, err := s.manager.Global().Exec(
		`UPDATE session_child_runs SET delivered_at = ? WHERE run_id IN (`+marks(len(runIDs))+`)`, args...)
	return err
}

// OwesWake reports whether a report should wake the session now.
func (s *Service) OwesWake(sessionID string) (bool, error) {
	var owes bool
	err := s.manager.Global().QueryRow(`
		SELECT EXISTS (
			SELECT 1 FROM session_child_runs r JOIN sessions p ON p.id = r.parent_session_id
			WHERE r.parent_session_id = ? AND r.delivered_at IS NULL AND r.ended_at IS NOT NULL
				AND r.started_by <> ? AND p.deleted_at IS NULL AND p.auto_wakes < ?)`,
		sessionID, StartedByUser, MaxAutoWakes).Scan(&owes)
	return owes, err
}

// ParentsOwed lists the sessions with a report to read.
func (s *Service) ParentsOwed() ([]string, error) {
	rows, err := s.manager.Global().Query(
		`SELECT DISTINCT parent_session_id FROM session_child_runs WHERE delivered_at IS NULL AND ended_at IS NOT NULL`)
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

// CountWake adds one automatic wake and returns how many there have been since
// the user's last message.
func (s *Service) CountWake(sessionID string) (count int, err error) {
	err = s.manager.Global().QueryRow(
		`UPDATE sessions SET auto_wakes = auto_wakes + 1 WHERE id = ? RETURNING auto_wakes`, sessionID).Scan(&count)
	return count, err
}

// WakesSpent reports whether a session has had all its automatic wakes.
func (s *Service) WakesSpent(sessionID string) (bool, error) {
	var spent bool
	err := s.manager.Global().QueryRow(`SELECT auto_wakes >= ? FROM sessions WHERE id = ?`, MaxAutoWakes, sessionID).Scan(&spent)
	if errors.Is(err, sql.ErrNoRows) {
		return false, nil
	}
	return spent, err
}

// ResetWakes starts the count of automatic wakes again.
func (s *Service) ResetWakes(sessionID string) error {
	_, err := s.manager.Global().Exec(`UPDATE sessions SET auto_wakes = 0 WHERE id = ? AND auto_wakes > 0`, sessionID)
	return err
}

// ExpectReports makes the open runs of a parent's children wake it when they
// end, whoever started them, and reports whether that covers all of childIDs.
func (s *Service) ExpectReports(parentID string, childIDs []string) (bool, error) {
	if len(childIDs) == 0 {
		return false, nil
	}
	where := ` WHERE parent_session_id = ? AND state IN (?, ?) AND child_session_id IN (` + marks(len(childIDs)) + `)`
	args := []any{parentID, ChildRunning, ChildWaiting}
	for _, id := range childIDs {
		args = append(args, id)
	}
	var covered int
	if err := s.manager.Global().QueryRow(
		`SELECT COUNT(DISTINCT child_session_id) FROM session_child_runs`+where, args...).Scan(&covered); err != nil {
		return false, err
	}
	if covered < len(childIDs) {
		return false, nil
	}
	_, err := s.manager.Global().Exec(
		`UPDATE session_child_runs SET started_by = ?`+where, append([]any{StartedBySession}, args...)...)
	return err == nil, err
}

// OpenChildTitles names the sessions below parentID that have not ended.
func (s *Service) OpenChildTitles(parentID string) ([]string, error) {
	rows, err := s.manager.Global().Query(`
		SELECT DISTINCT c.id, c.title FROM session_child_runs r JOIN sessions c ON c.id = r.child_session_id
		WHERE r.parent_session_id = ? AND r.delivered_at IS NULL AND r.state IN (?, ?) AND c.deleted_at IS NULL AND r.run_id NOT LIKE '`+askPrefix+`%'`, parentID, ChildRunning, ChildWaiting)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []string
	for rows.Next() {
		var id, title string
		if err := rows.Scan(&id, &title); err != nil {
			return nil, err
		}
		out = append(out, `"`+title+`" (`+id+`)`)
	}
	return out, rows.Err()
}

// HasOpenChildren reports whether a session below parentID is at work, or, with
// asking, waits for the user.
func (s *Service) HasOpenChildren(parentID string, asking bool) (bool, error) {
	second := ChildRunning
	if asking {
		second = ChildWaiting
	}
	var open bool
	err := s.manager.Global().QueryRow(`
		SELECT EXISTS (
			SELECT 1 FROM session_child_runs r JOIN sessions c ON c.id = r.child_session_id
			WHERE r.parent_session_id = ? AND r.delivered_at IS NULL AND r.state IN (?, ?) AND c.deleted_at IS NULL)`,
		parentID, ChildRunning, second).Scan(&open)
	return open, err
}

// ChildRunsHold says why a session can't move to another server because of the
// sessions it started or the one that started it, or "".
func (s *Service) ChildRunsHold(sessionID string) (string, error) {
	var asks, below, unread, owes bool
	err := s.manager.Global().QueryRow(`
		SELECT
			EXISTS (SELECT 1 FROM session_child_runs WHERE child_session_id = ? AND state = ?),
			EXISTS (SELECT 1 FROM session_child_runs WHERE parent_session_id = ? AND state IN (?, ?, ?)),
			EXISTS (SELECT 1 FROM session_child_runs WHERE parent_session_id = ? AND ended_at IS NOT NULL AND delivered_at IS NULL),
			EXISTS (SELECT 1 FROM session_child_runs WHERE child_session_id = ? AND ended_at IS NOT NULL AND delivered_at IS NULL)`,
		sessionID, ChildWaiting, sessionID, ChildRunning, ChildWaiting, ChildQueued, sessionID, sessionID).Scan(&asks, &below, &unread, &owes)
	switch {
	case err != nil:
		return "", err
	case asks:
		return "This chat is waiting for your answer to a question.", nil
	case below:
		return "A session this chat started or wrote to has not finished yet.", nil
	case unread:
		return "A report came in that this chat has not read yet.", nil
	case owes:
		return "Another session has not read this chat's report yet.", nil
	}
	return "", nil
}

func marks(n int) string {
	return strings.TrimSuffix(strings.Repeat("?, ", n), ", ")
}
