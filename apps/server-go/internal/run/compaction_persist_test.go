package run

import (
	"strings"
	"testing"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func persistFixture(t *testing.T) (*Service, string) {
	t.Helper()
	manager, err := db.Open(db.OpenOptions{Path: ":memory:"})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(manager.Close)
	sessions := services.NewSessionService(manager)
	header, err := sessions.Create(types.CreateSessionOptions{Cwd: t.TempDir(), ModelID: "m", Provider: "mock"})
	if err != nil {
		t.Fatal(err)
	}
	return NewService(sessions), header.ID
}

func TestCompactionCheckpointSurvivesARestart(t *testing.T) {
	svc, id := persistFixture(t)
	history := []any{
		loop.UserMessage{Role: loop.RoleUser, Content: "a"},
		loop.AssistantMessage{Role: loop.RoleAssistant, Content: []any{loop.TextPart{Type: "text", Text: "b"}}},
		loop.UserMessage{Role: loop.RoleUser, Content: "c"},
	}
	compacted := []any{
		loop.UserMessage{Role: loop.RoleUser, Content: "[summary] " + "THE SUMMARY"},
		loop.UserMessage{Role: loop.RoleUser, Content: "c"},
	}

	cp := svc.checkpoint(id)
	cp.Set(history, compacted)
	svc.persistCheckpoint(id, cp)

	// A restart: a new service sharing the same databases has no memory of it.
	restarted := &Service{sessions: svc.sessions}
	got, ok := restarted.checkpoint(id).Apply(append(append([]any{}, history...), loop.UserMessage{Role: loop.RoleUser, Content: "d"}))
	if !ok {
		t.Fatal("a saved checkpoint must be reused after a restart, not recomputed")
	}
	first, _ := got[0].(loop.UserMessage)
	if !strings.Contains(first.Content, "THE SUMMARY") {
		t.Fatalf("restored prefix lost the summary: %#v", got[0])
	}
	if last, _ := got[len(got)-1].(loop.UserMessage); last.Content != "d" {
		t.Fatalf("new messages must be appended after the saved prefix, got %#v", got[len(got)-1])
	}
}

func TestPersistedCheckpointIsDroppedWhenHistoryChanged(t *testing.T) {
	svc, id := persistFixture(t)
	history := []any{
		loop.UserMessage{Role: loop.RoleUser, Content: "a"},
		loop.UserMessage{Role: loop.RoleUser, Content: "b"},
	}
	cp := svc.checkpoint(id)
	cp.Set(history, []any{loop.UserMessage{Role: loop.RoleUser, Content: "summary"}})
	svc.persistCheckpoint(id, cp)

	restarted := &Service{sessions: svc.sessions}
	edited := []any{
		loop.UserMessage{Role: loop.RoleUser, Content: "a"},
		loop.UserMessage{Role: loop.RoleUser, Content: "CHANGED"},
	}
	if _, ok := restarted.checkpoint(id).Apply(edited); ok {
		t.Fatal("a saved checkpoint must not be applied to a history it no longer matches")
	}
}

func TestNoSavedCheckpointMeansNoReuse(t *testing.T) {
	svc, id := persistFixture(t)
	if _, ok := svc.checkpoint(id).Apply([]any{loop.UserMessage{Role: loop.RoleUser, Content: "a"}}); ok {
		t.Fatal("a session that was never compacted has nothing to reuse")
	}
}
