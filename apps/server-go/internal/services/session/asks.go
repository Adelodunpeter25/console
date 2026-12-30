// Messages between pilots. One that wants an answer has a row in
// session_child_runs like a child run, with the pilot that was asked in the
// child's place, so the answer reaches the one that asked as a report.
package session

import (
	"database/sql"
	"errors"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// ChildQueued is a message that the pilot it went to has not read yet.
const ChildQueued = "queued"

const askPrefix = "ask_"

// PilotChats lists every pilot chat, oldest first.
func (s *Service) PilotChats() ([]types.SessionHeader, error) {
	rows, err := s.manager.Global().Query(`
		SELECT ` + sessionColumns + ` FROM sessions
		WHERE pilot = 1 AND deleted_at IS NULL AND moved_to IS NULL ORDER BY created_at`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	return scanSessionRows(rows)
}

// CountMessage counts a message between two pilots as an automatic wake of
// the one it goes to, and reports whether it may go. The count goes on from the
// sender's, so two that keep writing to each other stop together. What a sender
// writes in a turn its user started begins at one.
func (s *Service) CountMessage(from, to string) (bool, error) {
	var sent int
	if err := s.manager.Global().QueryRow(`SELECT auto_wakes FROM sessions WHERE id = ?`, from).Scan(&sent); err != nil {
		return false, err
	}
	res, err := s.manager.Global().Exec(`
		UPDATE sessions SET auto_wakes = CASE WHEN ? = 0 THEN 1 ELSE MAX(auto_wakes, ?) + 1 END
		WHERE id = ? AND (? = 0 OR MAX(auto_wakes, ?) < ?)`, sent, sent, to, sent, sent, MaxAutoWakes)
	if err != nil {
		return false, err
	}
	n, err := res.RowsAffected()
	return n > 0, err
}

// NewAskID names a message that wants an answer. It travels as the prompt's
// client message id, so it is still known after a wait in the queue.
func NewAskID() string { return askPrefix + utils.RandomID() }

// IsAsk reports whether a client message id is one of NewAskID.
func IsAsk(id string) bool { return strings.HasPrefix(id, askPrefix) }

// Ask records that from is owed the answer to a message it is about to send.
func (s *Service) Ask(askID, from, to string) error {
	_, err := s.manager.Global().Exec(`
		INSERT INTO session_child_runs (run_id, child_session_id, parent_session_id, started_by, state, started_at)
		VALUES (?, ?, ?, ?, ?, ?)`, askID, to, from, StartedBySession, ChildQueued, utils.NowMillis())
	return err
}

// ForgetAsk drops a message that could not be sent.
func (s *Service) ForgetAsk(askID string) error {
	_, err := s.manager.Global().Exec(`DELETE FROM session_child_runs WHERE run_id = ? AND state = ?`, askID, ChildQueued)
	return err
}

// AskRead records that a turn is working on the message now.
func (s *Service) AskRead(askID string) error {
	_, err := s.manager.Global().Exec(
		`UPDATE session_child_runs SET state = ? WHERE run_id = ? AND state = ?`, ChildRunning, askID, ChildQueued)
	return err
}

// OpenAsks lists the messages in the given state that sessionID has not answered.
func (s *Service) OpenAsks(sessionID, state string) ([]ChildRun, error) {
	return s.childRuns(`child_session_id = ? AND state = ? AND run_id LIKE '`+askPrefix+`%'`, sessionID, state)
}

// EndAsk records the answer to a message. Only the first call counts.
func (s *Service) EndAsk(runID, state, summary string) error {
	_, err := s.manager.Global().Exec(
		`UPDATE session_child_runs SET state = ?, summary = ?, ended_at = ? WHERE run_id = ? AND ended_at IS NULL`,
		state, nullString(summary), utils.NowMillis(), runID)
	return err
}

// ProjectName is the name of a session's project, or "".
func (s *Service) ProjectName(sessionID string) (string, error) {
	var name string
	err := s.manager.Global().QueryRow(
		`SELECT p.name FROM sessions s JOIN projects p ON p.id = s.project_id WHERE s.id = ?`, sessionID).Scan(&name)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}
	return name, err
}
