package tests

import (
	"testing"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func partsStore(t *testing.T) (*services.SessionService, *db.DB) {
	t.Helper()
	manager, err := db.Open(db.OpenOptions{Path: ":memory:"})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(manager.Close)
	return services.NewSessionService(manager), manager
}

func refSession(t *testing.T, s *services.SessionService, title, project string) types.SessionHeader {
	t.Helper()
	pid := project
	h, err := s.Create(types.CreateSessionOptions{Title: title, Cwd: t.TempDir(), ProjectID: &pid, ModelID: "m", Provider: "p"})
	if err != nil {
		t.Fatal(err)
	}
	return h
}

func mustJSON(s string) string { b, _ := json.Marshal(s); return string(b) }

func say(id, role, text string) types.AgentMessage {
	switch role {
	case "user":
		return types.AgentMessage{ID: id, Role: "user", Data: []byte(`{"user":{"content":` + mustJSON(text) + `}}`)}
	default:
		return types.AgentMessage{ID: id, Role: "assistant", Data: []byte(`{"assistant":{"id":"` + id + `","content":[{"text":{"text":` + mustJSON(text) + `}}],"stopReason":"stop"}}`)}
	}
}
