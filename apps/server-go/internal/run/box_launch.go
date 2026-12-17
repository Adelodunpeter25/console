// Box launch flow, shared by the HTTP routes and the console control
// surface: create the session row first, copy the project folder in the
// background, then run the stored first prompt (if any).
package run

import (
	"strings"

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
		services.WorktreeLaunches.MarkFailed(launch.SessionID, "session not found")
		return
	}
	if header.Box == nil {
		info, err := boxsvc.Create(launch.Source)
		if err != nil {
			services.WorktreeLaunches.MarkFailed(launch.SessionID, err.Error())
			return
		}
		if _, err := s.sessions.AttachBox(launch.SessionID, info); err != nil {
			_ = boxsvc.Remove(info.Path)
			services.WorktreeLaunches.MarkFailed(launch.SessionID, err.Error())
			return
		}
	}
	if strings.TrimSpace(launch.Prompt.Text) == "" {
		services.WorktreeLaunches.Clear(launch.SessionID)
		return
	}
	prompt := Prompt{
		Text: strings.TrimSpace(launch.Prompt.Text), ContextFiles: launch.Prompt.ContextFiles,
		ModelID: launch.Prompt.ModelID, Provider: launch.Prompt.Provider,
		ApprovalMode: launch.Prompt.ApprovalMode, Thinking: launch.Prompt.Thinking,
	}
	for _, a := range launch.Prompt.Attachments {
		prompt.Attachments = append(prompt.Attachments, Attachment{Data: a.Data, MimeType: a.MimeType})
	}
	if _, err := s.StartRun(launch.SessionID, prompt); err != nil {
		services.WorktreeLaunches.MarkFailed(launch.SessionID, err.Error())
		return
	}
	services.WorktreeLaunches.Clear(launch.SessionID)
}
