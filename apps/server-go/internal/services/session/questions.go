// Questions a child session has asked the user. They are kept until the turn
// that reads the answers has started, so neither a restart nor a long wait loses
// one.
package session

import (
	"database/sql"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Kinds of question.
const (
	QuestionAsk        = "question"
	QuestionFullAccess = "full_access"
)

// SavedQuestion is one question. Request and Answer are the caller's JSON;
// Answer is empty until the user has answered.
type SavedQuestion struct {
	ID, Kind, Request, Answer string
}

func (s *Service) questionsDB(sessionID string) (*sql.DB, error) {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return nil, err
	}
	return s.manager.Session(sessionID, projectID)
}

func (s *Service) SaveQuestion(sessionID string, q SavedQuestion) error {
	conn, err := s.questionsDB(sessionID)
	if err != nil || conn == nil {
		return err
	}
	_, err = conn.Exec(`INSERT INTO session_questions (request_id, kind, request, created_at) VALUES (?, ?, ?, ?)`,
		q.ID, q.Kind, q.Request, utils.NowMillis())
	return err
}

// Questions lists the session's saved questions, oldest first.
func (s *Service) Questions(sessionID string) ([]SavedQuestion, error) {
	conn, err := s.questionsDB(sessionID)
	if err != nil || conn == nil {
		return nil, err
	}
	rows, err := conn.Query(`SELECT request_id, kind, request, COALESCE(answer, '') FROM session_questions ORDER BY created_at, rowid`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []SavedQuestion
	for rows.Next() {
		var q SavedQuestion
		if err := rows.Scan(&q.ID, &q.Kind, &q.Request, &q.Answer); err != nil {
			return nil, err
		}
		out = append(out, q)
	}
	return out, rows.Err()
}

// SaveAnswer reports whether the question was there and still open.
func (s *Service) SaveAnswer(sessionID, requestID, answer string) (bool, error) {
	conn, err := s.questionsDB(sessionID)
	if err != nil || conn == nil {
		return false, err
	}
	res, err := conn.Exec(`UPDATE session_questions SET answer = ?, answered_at = ? WHERE request_id = ? AND answer IS NULL`,
		answer, utils.NowMillis(), requestID)
	if err != nil {
		return false, err
	}
	n, err := res.RowsAffected()
	return n > 0, err
}

func (s *Service) DeleteQuestion(sessionID, requestID string) error {
	conn, err := s.questionsDB(sessionID)
	if err != nil || conn == nil {
		return err
	}
	_, err = conn.Exec(`DELETE FROM session_questions WHERE request_id = ?`, requestID)
	return err
}

func (s *Service) ClearQuestions(sessionID string) error {
	conn, err := s.questionsDB(sessionID)
	if err != nil || conn == nil {
		return err
	}
	_, err = conn.Exec(`DELETE FROM session_questions`)
	return err
}
