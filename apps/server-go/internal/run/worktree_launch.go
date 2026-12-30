package run

import (
	"errors"
	"log/slog"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// StartWorktreeLaunch makes a session's worktree in the background, then runs
// the prompt, if there is one.
func (s *Service) StartWorktreeLaunch(sessionID string, spec types.CreateWorktreeSpec, prompt services.LaunchPrompt) {
	services.WorktreeLaunches.Start(sessionID, services.LaunchWorktree, "", spec, prompt)
	s.RunWorktreeLaunch(services.SessionLaunch{
		SessionID: sessionID, Kind: services.LaunchWorktree, Worktree: spec, Prompt: prompt,
		State: services.LaunchProvisioning,
	})
}

// RunWorktreeLaunch runs a registered launch in the background, moving the
// registry entry through provisioning → cleared (ready) or failed. Retry skips
// the attach when the session already owns the worktree: a failed run-start
// after a successful attach must not die on ErrWorktreeAlreadyOwned.
func (s *Service) RunWorktreeLaunch(launch services.SessionLaunch) {
	go func() {
		defer crashreport.Recover()
		header, err := s.sessions.Header(launch.SessionID)
		if err != nil || header == nil {
			s.launchFailed(launch.SessionID, "session not found")
			return
		}
		if header.Worktree == nil {
			spec := launch.Worktree
			if _, err := s.sessions.AttachWorktree(launch.SessionID, &spec); err != nil {
				s.launchFailed(launch.SessionID, err.Error())
				return
			}
		}
		s.startLaunched(launch)
	}()
}

// startLaunched runs a launch's prompt once the folder is there.
func (s *Service) startLaunched(launch services.SessionLaunch) {
	if text := strings.TrimSpace(launch.Prompt.Text); text != "" {
		prompt := Prompt{
			Text: text, ContextFiles: launch.Prompt.ContextFiles,
			ModelID: launch.Prompt.ModelID, Provider: launch.Prompt.Provider,
			ApprovalMode: launch.Prompt.ApprovalMode, Thinking: launch.Prompt.Thinking,
			Source: launch.Prompt.Source, SourceProvider: launch.Prompt.SourceProvider, SenderSessionID: launch.Prompt.SenderSessionID,
			// It was sent before the folder was made, so it does not end a Stop all.
			queuedIn: launch.SessionID,
		}
		for _, a := range launch.Prompt.Attachments {
			prompt.Attachments = append(prompt.Attachments, Attachment{Data: a.Data, MimeType: a.MimeType})
		}
		_, err := s.StartRun(launch.SessionID, prompt)
		if errors.Is(err, ErrActive) && session.ConductorEnabled() {
			_, err = s.stage(launch.SessionID, prompt, true)
		}
		if err != nil {
			s.launchFailed(launch.SessionID, err.Error())
			return
		}
	}
	services.WorktreeLaunches.Clear(launch.SessionID)
	// A prompt sent while the folder was being made is waiting.
	if _, err := s.startStagedIfIdle(launch.SessionID); err != nil {
		slog.Warn("start prompt queued during launch", "session", launch.SessionID, "error", err)
	}
}
