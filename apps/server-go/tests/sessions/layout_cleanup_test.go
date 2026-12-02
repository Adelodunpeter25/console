// A chat's saved workspace layout must go when the chat is permanently
// deleted, or the row is orphaned forever.
package tests

import (
	"testing"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	layoutsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/layout"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func TestPermanentDeleteRemovesSessionLayout(t *testing.T) {
	sessions, _, dir := newScratchStore(t)
	header, err := sessions.Create(types.CreateSessionOptions{ProjectNull: true})
	if err != nil {
		t.Fatalf("create: %v", err)
	}

	manager, err := db.Open(db.OpenOptions{Path: dir + "/console-global.db"})
	if err != nil {
		t.Fatalf("open db: %v", err)
	}
	t.Cleanup(manager.Close)
	layouts := layoutsvc.NewService(manager)
	if _, err := layouts.Put(header.ID, 1, `{"root":{}}`); err != nil {
		t.Fatalf("put layout: %v", err)
	}

	if _, err := sessions.SoftDelete(header.ID); err != nil {
		t.Fatalf("soft delete: %v", err)
	}
	if got, _ := layouts.Get(header.ID); got == nil {
		t.Fatal("layout must survive a soft delete so restore keeps it")
	}
	if _, err := sessions.PermanentDelete(header.ID); err != nil {
		t.Fatalf("permanent delete: %v", err)
	}
	if got, _ := layouts.Get(header.ID); got != nil {
		t.Fatalf("layout should be removed with its chat, got %+v", got)
	}
}
