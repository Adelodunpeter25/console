// The saved-prompt methods: console.savedPrompt.* — reusable prompt snippets
// the agent manages on the user's behalf. They share the store behind
// /api/prompts, so changes show up in the same chips clients already render.
package console

import (
	"context"
	"fmt"

	"google.golang.org/protobuf/encoding/protojson"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	promptsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/prompt"
)

var protoMarshal = protojson.MarshalOptions{}

func requireSavedPrompts(r *Runtime) (*promptsvc.Service, error) {
	if r.savedPrompts == nil {
		return nil, fmt.Errorf("saved prompts are unavailable")
	}
	return r.savedPrompts, nil
}

func savedPromptPayload(p *promptsvc.Prompt) map[string]any {
	return map[string]any{
		"id": p.ID, "name": p.Name, "content": p.Content, "enabled": p.Enabled,
		"created_at": p.CreatedAt, "updated_at": p.UpdatedAt, "project_id": p.ProjectID,
	}
}

// publishSavedPrompt mirrors the /api/prompts routes: clients apply the
// canonically encoded payload locally instead of refetching the list.
func publishSavedPrompt(op string, p *promptsvc.Prompt) {
	raw, err := protoMarshal.Marshal(&consolev1.Prompt{
		Id: p.ID, Name: p.Name, Content: p.Content, Enabled: p.Enabled,
		CreatedAt: p.CreatedAt, UpdatedAt: p.UpdatedAt, ProjectId: p.ProjectID,
	})
	if err != nil {
		return
	}
	events.Publish(events.EntityPrompt, p.ID, op, string(raw))
}

// savedPromptProject resolves the project scope for list/create: an explicit
// project_id (empty means global, or every prompt when listing) wins, and an
// omitted one defaults to this session's project.
func savedPromptProject(r *Runtime, args map[string]any) (string, error) {
	if _, present := args["project_id"]; present {
		return optionalString(args, "project_id")
	}
	return r.projectID, nil
}

// savedPromptsList lists saved prompts with their full content. It defaults
// to this session's project (plus global prompts).
func (r *Runtime) savedPromptsList(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	store, err := requireSavedPrompts(r)
	if err != nil {
		return nil, err
	}
	projectID, err := savedPromptProject(r, args)
	if err != nil {
		return nil, err
	}
	list, err := store.List(projectID)
	if err != nil {
		return nil, err
	}
	out := make([]map[string]any, 0, len(list))
	for i := range list {
		out = append(out, savedPromptPayload(&list[i]))
	}
	return marshalResult(out)
}

// savedPromptsGet reads one saved prompt by id.
func (r *Runtime) savedPromptsGet(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	store, err := requireSavedPrompts(r)
	if err != nil {
		return nil, err
	}
	id, err := stringArg(args, "id")
	if err != nil {
		return nil, err
	}
	p, err := store.Get(id)
	if err != nil {
		return nil, err
	}
	return marshalResult(savedPromptPayload(p))
}

// savedPromptsCreate saves a reusable prompt. It defaults to this
// session's project; pass an empty project_id to save it globally.
func (r *Runtime) savedPromptsCreate(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	store, err := requireSavedPrompts(r)
	if err != nil {
		return nil, err
	}
	name, err := stringArg(args, "name")
	if err != nil {
		return nil, err
	}
	content, err := stringArg(args, "content")
	if err != nil {
		return nil, err
	}
	projectID, err := savedPromptProject(r, args)
	if err != nil {
		return nil, err
	}
	created, err := store.Create(name, content, projectID)
	if err != nil {
		return nil, err
	}
	publishSavedPrompt(events.OpCreated, created)
	return marshalResult(savedPromptPayload(created))
}

// savedPromptsUpdate changes only the fields given. An empty project_id
// makes the prompt global.
func (r *Runtime) savedPromptsUpdate(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	store, err := requireSavedPrompts(r)
	if err != nil {
		return nil, err
	}
	id, err := stringArg(args, "id")
	if err != nil {
		return nil, err
	}
	var upd promptsvc.Update
	if _, present := args["name"]; present {
		value, err := optionalString(args, "name")
		if err != nil {
			return nil, err
		}
		upd.Name = &value
	}
	if _, present := args["content"]; present {
		value, err := optionalString(args, "content")
		if err != nil {
			return nil, err
		}
		upd.Content = &value
	}
	if _, present := args["enabled"]; present {
		value, err := optionalBool(args, "enabled", false)
		if err != nil {
			return nil, err
		}
		upd.Enabled = &value
	}
	if _, present := args["project_id"]; present {
		value, err := optionalString(args, "project_id")
		if err != nil {
			return nil, err
		}
		upd.ProjectID = &value
	}
	updated, err := store.Update(id, upd)
	if err != nil {
		return nil, err
	}
	publishSavedPrompt(events.OpUpdated, updated)
	return marshalResult(savedPromptPayload(updated))
}

// savedPromptsDelete removes a saved prompt by id.
func (r *Runtime) savedPromptsDelete(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	store, err := requireSavedPrompts(r)
	if err != nil {
		return nil, err
	}
	id, err := stringArg(args, "id")
	if err != nil {
		return nil, err
	}
	deleted, err := store.Delete(id)
	if err != nil {
		return nil, err
	}
	if !deleted {
		return nil, fmt.Errorf("no saved prompt %q", id)
	}
	events.Publish(events.EntityPrompt, id, events.OpDeleted, "")
	return marshalResult(map[string]any{"id": id, "deleted": true})
}
