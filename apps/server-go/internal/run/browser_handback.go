package run

import (
	"log/slog"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
)

// browserHandedBack wakes an idle agent the way finished background work does,
// so it looks at the page the user just used. A running agent needs nothing:
// its browser steps were waiting and carry on.
func (s *Service) browserHandedBack(sessionID string) {
	work := s.BackgroundWorkManager()
	if work == nil || s.IsActive(sessionID) {
		return
	}
	item, err := work.Register(background.Options{SessionID: sessionID, Kind: background.KindBrowser})
	if err != nil {
		slog.Warn("browser hand back failed", "session", sessionID, "error", err)
		return
	}
	_, _ = work.Complete(item.ID, sessionID, background.StatusCompleted,
		"The user finished using the browser and handed it back. The page may have changed: look at it again before carrying on.", "", nil)
}
