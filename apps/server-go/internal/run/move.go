// Moving a chat to another server: what this package knows about whether a chat
// is still, and what the move needs from the rest of Console.
package run

import (
	"cmp"
	"context"
	"fmt"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

func (s *Service) moveLock(sessionID string) error {
	if s.sessions == nil {
		return nil
	}
	return s.sessions.MoveLock(sessionID)
}

// MoveLock returns the error for work on a chat that is on another server or on
// its way there.
func (s *Service) MoveLock(sessionID string) error { return s.moveLock(sessionID) }

// MovableChats is Console's side of moving chats between servers.
func (s *Service) MovableChats(projects *projectssvc.ProjectService) remote.Chats {
	return movableChats{s, projects}
}

type movableChats struct {
	s        *Service
	projects *projectssvc.ProjectService
}

func (m movableChats) Busy(chat string) error {
	if what := m.s.runningIn(chat); what != "" {
		return &remote.MoveError{Code: "busy", Reason: what}
	}
	return nil
}

func (m movableChats) Hold(chat, server string) error {
	if !session.HoldForMove(chat, server) {
		if err := m.s.sessions.MoveLock(chat); err != nil {
			return err
		}
		return remote.MovingError(server)
	}
	// Whatever starts from now on sees the lock, and what started before is seen
	// here.
	if err := m.Busy(chat); err != nil {
		session.ReleaseMove(chat)
		return err
	}
	return nil
}

func (m movableChats) Release(chat string) { session.ReleaseMove(chat) }

// runningIn says what in the chat has to end before it can move, or "".
func (s *Service) runningIn(sessionID string) string {
	if header, err := s.sessions.Header(sessionID); err == nil && header != nil && header.Temporary {
		return "This is a temporary session, which stays on its server."
	}
	if s.IsActive(sessionID) {
		return "The chat is working. Stop it or wait until it is done."
	}
	if _, busy := compacting.Load(sessionID); busy {
		return "The chat is being compacted. Wait until that is done."
	}
	if queued, err := s.sessions.GetQueuedPrompt(sessionID); err != nil || queued != nil {
		return "A prompt is still queued in this chat."
	}
	if hold, err := s.sessions.ChildRunsHold(sessionID); err != nil || hold != "" {
		return cmp.Or(hold, "Console could not check the sessions around this chat.")
	}
	if launch := services.WorktreeLaunches.Get(sessionID); launch != nil {
		return "The chat's folder is still being made."
	}
	if work := s.BackgroundWorkManager(); work != nil {
		for _, item := range work.List(sessionID) {
			if item.Status != background.StatusRunning {
				continue
			}
			if item.Kind == background.KindSubagent {
				return "A subagent is still running in this chat."
			}
			if item.Kind == background.KindSession {
				return "This chat waits for the result of another session."
			}
			return "A background command is still running in this chat."
		}
		if work.HasUndelivered(sessionID) {
			if !s.hasNews(sessionID) || s.held(sessionID) {
				return "This chat has not read a report yet. It does so with your next message there."
			}
			return "Background work has just finished, and the chat is about to continue."
		}
	}
	if jobs := s.bashJobManager(); jobs != nil {
		for _, job := range jobs.List(sessionID) {
			if job.FinishedAt == "" {
				return "A command is still running in this chat."
			}
		}
	}
	return ""
}

func (m movableChats) About(chat string) (*remote.ChatInfo, error) {
	return m.s.sessions.AboutMove(chat)
}

func (m movableChats) Pack(ctx context.Context, chat, dir string) ([]remote.Item, error) {
	return m.s.sessions.PackForMove(ctx, chat, dir)
}

func (m movableChats) Mark(chat string, to *remote.Moved) error {
	if to != nil && to.Pending {
		left, err := m.staysBehind(chat)
		if err != nil {
			return err
		}
		to.Left = left
	}
	return m.s.sessions.MarkMoved(chat, to)
}

// staysBehind names what the user may miss on the other server.
func (m movableChats) staysBehind(chat string) ([]string, error) {
	store := m.s.webhookStore()
	if store == nil {
		return nil, nil
	}
	hooks, err := store.ListForSession(chat)
	if err != nil || len(hooks) == 0 {
		return nil, err
	}
	if len(hooks) == 1 {
		return []string{"1 webhook"}, nil
	}
	return []string{fmt.Sprintf("%d webhooks", len(hooks))}, nil
}

func (m movableChats) Marked() ([]remote.Moved, error) { return m.s.sessions.MovedChats() }

func (m movableChats) Retire(chat string, to remote.Moved) error {
	if err := m.s.sessions.RetireMoved(chat, to); err != nil {
		return err
	}
	session.ReleaseMove(chat)
	m.s.NotifySessionDeleted(chat)
	return nil
}

func (m movableChats) ChildrenChanged(chat string) { m.s.sessions.PublishChildren(chat) }

func (m movableChats) Changed(chat string) { m.s.sessions.PublishUpdated(chat) }

func (m movableChats) Providers(ctx context.Context, provider, model string) (list []remote.Provider, has bool) {
	for _, entry := range providers.ListProvidersWithContext(ctx) {
		if !entry.Connected {
			continue
		}
		row := remote.Provider{Name: entry.Name, DisplayName: entry.DisplayName, Models: make([]remote.Model, len(entry.Models))}
		for i, known := range entry.Models {
			row.Models[i] = remote.Model{ID: known.ID, Provider: known.Provider}
			has = has || entry.Name == provider && strings.EqualFold(known.ID, model)
		}
		if entry.Name == provider && !has {
			// The list can be missing or out of date, for example while offline.
			_, found := providers.ResolveLiveModel(ctx, provider, model)
			has = found || len(entry.Models) == 0
		}
		list = append(list, row)
	}
	return list, has
}

func (m movableChats) Prepare(ctx context.Context, a *remote.Arrival) error {
	if a.Project != "" {
		a.ProjectID = utils.RandomID()
		if info, err := m.projects.GetByDir(a.Project); err == nil {
			a.ProjectID = info.ID
		}
	}
	return m.s.sessions.PrepareMoved(ctx, a)
}

func (m movableChats) Activate(a *remote.Arrival) error {
	projectID, err := m.project(a)
	if err != nil {
		return err
	}
	return m.s.sessions.ActivateMoved(a, projectID)
}

// project is the id of the chat's project here, which is added if need be.
func (m movableChats) project(a *remote.Arrival) (string, error) {
	if a.Project == "" {
		return "", nil
	}
	info, err := m.projects.GetByDir(a.Project)
	if err != nil {
		info, err = m.projects.Create(projectssvc.CreateProjectOptions{ID: a.ProjectID, Name: filepath.Base(a.Project), Dir: a.Project})
	}
	return info.ID, err
}

func (m movableChats) Discard(a *remote.Arrival) {
	var info types.ProjectInfo
	if a.Project != "" {
		var err error
		if info, err = m.projects.GetByDir(a.Project); err != nil {
			return // nothing was put in place yet
		}
	}
	m.s.sessions.DiscardMoved(a, info.ID)
}

func (m movableChats) Taken(repo, branch string) error {
	return m.s.sessions.ReleaseBranch(repo, branch)
}
