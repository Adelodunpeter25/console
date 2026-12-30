package console

import (
	"context"
	"errors"
	"fmt"
	"slices"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func (r *Runtime) sessionsPilots(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	if err := r.requireSessions(); err != nil {
		return nil, err
	}
	if !session.PilotEnabled() {
		return nil, errors.New("console.session.pilots is turned off")
	}
	projectID, err := optionalString(args, "project_id")
	if err != nil {
		return nil, err
	}
	chats, err := r.sessions.PilotChats()
	if err != nil {
		return nil, err
	}
	out := make([]map[string]any, 0, len(chats))
	for _, chat := range chats {
		if chat.ID == r.sessionID || projectID != "" && !slices.Contains(chat.PilotProjectIDs, projectID) {
			continue
		}
		projects, err := r.sessions.PilotProjects(chat.ID)
		if err != nil {
			return nil, err
		}
		names := make([]map[string]string, 0, len(projects))
		for _, project := range projects {
			names = append(names, map[string]string{"project_id": project.ID, "name": project.Name, "path": project.Path})
		}
		out = append(out, map[string]any{
			"session_id": chat.ID, "title": chat.Title, "projects": names,
			"working": r.active != nil && r.active(chat.ID),
		})
	}
	return marshalResult(out)
}

// toPilot prepares a message from one pilot to another: it says who sent it.
// With wantsReport the answer is owed, under askID.
func (r *Runtime) toPilot(from, to *types.SessionHeader, text string, wantsReport bool) (message, askID string, err error) {
	held, err := r.sessions.Held(to.ID)
	if err != nil {
		return "", "", err
	}
	if held {
		return "", "", errors.New("not sent: the user stopped that pilot, and only they can start it again. Tell your user if it matters")
	}
	allowed, err := r.sessions.CountMessage(from.ID, to.ID)
	if err != nil {
		return "", "", err
	}
	if !allowed {
		return "", "", fmt.Errorf("not sent: you and that pilot have woken each other %d times since a user last wrote. Tell your user where things stand; it goes on once they write", session.MaxAutoWakes)
	}
	project, err := r.sessions.ProjectName(from.ID)
	if err != nil {
		return "", "", err
	}
	answer := "It expects no answer."
	if wantsReport {
		answer = "Your final reply of this turn goes back to it by itself."
		askID = session.NewAskID()
		if err := r.sessions.Ask(askID, from.ID, to.ID); err != nil {
			return "", "", err
		}
	}
	return fmt.Sprintf("[From the pilot %q of project %q, session %s. It is not the user. %s]\n\n%s", from.Title, project, from.ID, answer, text), askID, nil
}

// newSessionModel is what a session that caller starts runs on when nobody named
// a model: what the user picked for the sessions of a pilot, or caller's own.
func (r *Runtime) newSessionModel(caller *types.SessionHeader) (provider, model, thinking string) {
	if caller.Pilot && session.PilotEnabled() {
		if provider, model, err := r.sessions.SessionModel(caller.ID); err == nil && model != "" {
			return provider, model, ""
		}
	}
	if caller.ThinkingLevel != nil {
		thinking = *caller.ThinkingLevel
	}
	return caller.Provider, caller.ModelID, thinking
}
