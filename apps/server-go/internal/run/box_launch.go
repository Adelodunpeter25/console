// Box launch flow, shared by the HTTP routes and the console control
// surface: create the session row first, copy the project folder in the
// background, then run the stored first prompt (if any).
package run

import (
	boxsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// StartBoxProvision registers and starts a box copy. An empty prompt means
// the session was created without an immediate run (plain create with box).
func (s *Service) StartBoxProvision(sessionID, source string, prompt services.LaunchPrompt) {
	services.WorktreeLaunches.Start(sessionID, services.LaunchBox, source, types.CreateWorktreeSpec{}, prompt)
	go s.runBoxLaunch(services.SessionLaunch{
		SessionID: sessionID, Kind: services.LaunchBox, Source: source, Prompt: prompt,
		State: services.LaunchProvisioning,
	})
}

// RunBoxLaunch resumes one launch payload, used by the retry route after it
// has reset a failed launch back to provisioning.
func (s *Service) RunBoxLaunch(launch services.SessionLaunch) {
	go s.runBoxLaunch(launch)
}

func (s *Service) runBoxLaunch(launch services.SessionLaunch) {
	header, err := s.sessions.Header(launch.SessionID)
	if err != nil || header == nil {
		s.launchFailed(launch.SessionID, "session not found")
		return
	}
	if header.Box == nil {
		info, err := boxsvc.Create(launch.Source)
		if err != nil {
			s.launchFailed(launch.SessionID, err.Error())
			return
		}
		if _, err := s.sessions.AttachBox(launch.SessionID, info); err != nil {
			_ = boxsvc.Remove(info.Path)
			s.launchFailed(launch.SessionID, err.Error())
			return
		}
	}
	s.startLaunched(launch)
}
