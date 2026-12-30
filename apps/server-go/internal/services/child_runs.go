// Child runs, their reports and saved questions.
package services

import "github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"

func (s *SessionService) StartChildLaunch(childID, parentID string) error {
	return s.inner.StartChildLaunch(childID, parentID)
}

func (s *SessionService) StartChildRun(childID, parentID, runID, startedBy string) error {
	return s.inner.StartChildRun(childID, parentID, runID, startedBy)
}

func (s *SessionService) ChildRunParent(runID string) (string, error) {
	return s.inner.ChildRunParent(runID)
}

func (s *SessionService) ReportChildRun(runID string) error {
	return s.inner.ReportChildRun(runID)
}

func (s *SessionService) EndChildRun(runID, state, summary string) error {
	return s.inner.EndChildRun(runID, state, summary)
}

func (s *SessionService) EndChildLaunch(childID, failure string) (string, error) {
	return s.inner.EndChildLaunch(childID, failure)
}

func (s *SessionService) StopChildLaunch(childID string) error {
	return s.inner.StopChildLaunch(childID)
}

func (s *SessionService) DropWakeRun(runID string) error {
	return s.inner.DropWakeRun(runID)
}

func (s *SessionService) ChildRunsIn(state string) ([]session.ChildRun, error) {
	return s.inner.ChildRunsIn(state)
}

func (s *SessionService) WaitingChildRun(childID string) (*session.ChildRun, error) {
	return s.inner.WaitingChildRun(childID)
}

func (s *SessionService) OwedReports(parentID string) ([]session.ChildReport, error) {
	return s.inner.OwedReports(parentID)
}

func (s *SessionService) ReportsDelivered(runIDs []string) error {
	return s.inner.ReportsDelivered(runIDs)
}

func (s *SessionService) OwesWake(sessionID string) (bool, error) {
	return s.inner.OwesWake(sessionID)
}

func (s *SessionService) ParentsOwed() ([]string, error) {
	return s.inner.ParentsOwed()
}

func (s *SessionService) CountWake(sessionID string) (count int, err error) {
	return s.inner.CountWake(sessionID)
}

func (s *SessionService) HasOpenChildren(parentID string, asking bool) (bool, error) {
	return s.inner.HasOpenChildren(parentID, asking)
}

func (s *SessionService) WakesSpent(sessionID string) (bool, error) {
	return s.inner.WakesSpent(sessionID)
}

func (s *SessionService) ResetWakes(sessionID string) error {
	return s.inner.ResetWakes(sessionID)
}

func (s *SessionService) ExpectReports(parentID string, childIDs []string) (bool, error) {
	return s.inner.ExpectReports(parentID, childIDs)
}

func (s *SessionService) OpenChildTitles(parentID string) ([]string, error) {
	return s.inner.OpenChildTitles(parentID)
}

func (s *SessionService) ChildRunsHold(sessionID string) (string, error) {
	return s.inner.ChildRunsHold(sessionID)
}

func (s *SessionService) SaveQuestion(sessionID string, q session.SavedQuestion) error {
	return s.inner.SaveQuestion(sessionID, q)
}

func (s *SessionService) Questions(sessionID string) ([]session.SavedQuestion, error) {
	return s.inner.Questions(sessionID)
}

func (s *SessionService) SaveAnswer(sessionID, requestID, answer string) (bool, error) {
	return s.inner.SaveAnswer(sessionID, requestID, answer)
}

func (s *SessionService) DeleteQuestion(sessionID, requestID string) error {
	return s.inner.DeleteQuestion(sessionID, requestID)
}

func (s *SessionService) ClearQuestions(sessionID string) error {
	return s.inner.ClearQuestions(sessionID)
}

func (s *SessionService) Children(sessionID string) ([]session.ChildStatus, error) {
	return s.inner.Children(sessionID)
}

func (s *SessionService) HoldFamily(sessionID string) ([]string, error) {
	return s.inner.HoldFamily(sessionID)
}

func (s *SessionService) Held(sessionID string) (bool, error) {
	return s.inner.Held(sessionID)
}

func (s *SessionService) ReleaseHold(sessionID string) error {
	return s.inner.ReleaseHold(sessionID)
}

func (s *SessionService) SpentSessions() ([]session.SpentSession, error) {
	return s.inner.SpentSessions()
}

func (s *SessionService) TemporaryChildren(parentID string) ([]string, error) {
	return s.inner.TemporaryChildren(parentID)
}

func (s *SessionService) ReportQuietly(childID string) error {
	return s.inner.ReportQuietly(childID)
}

func (s *SessionService) OverdueSessions() ([]string, error) {
	return s.inner.OverdueSessions()
}
