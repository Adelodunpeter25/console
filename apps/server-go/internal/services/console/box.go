// console.box: inspect the calling session's box (an isolated copy of the
// project). Read-only on purpose: lifecycle stays with the UI.
package console

import (
	"context"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

func (r *Runtime) boxStatus(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	if r.sessions == nil {
		return nil, fmt.Errorf("session service is unavailable")
	}
	if err := jskernel.OnlyArgs(args, "session_id"); err != nil {
		return nil, err
	}
	id := r.sessionID
	if requested, err := optionalString(args, "session_id"); err != nil {
		return nil, err
	} else if requested != "" {
		id = requested
	}
	if id == "" {
		return nil, fmt.Errorf("session_id is required outside a session")
	}
	header, err := r.sessions.Header(id)
	if err != nil || header == nil {
		return nil, fmt.Errorf("session %q not found", id)
	}
	if header.Box == nil {
		return nil, fmt.Errorf("session %q does not run in a box", id)
	}
	box := header.Box
	out := map[string]any{
		"session_id": id,
		"name":       box.Name,
		"path":       box.Path,
		"source":     box.Source,
	}
	if info, err := os.Stat(box.Path); err != nil || !info.IsDir() {
		out["exists"] = false
	} else {
		out["exists"] = true
		usage, err := boxDiskUsage(box.Path)
		if err != nil {
			return nil, err
		}
		out["usage_bytes"] = usage
	}
	if r.ports != nil {
		projectID := ""
		if header.ProjectID != nil {
			projectID = *header.ProjectID
		}
		out["ports"] = r.ports.List("localhost", projectID)
	}
	data, err := json.Marshal(out)
	if err != nil {
		return nil, err
	}
	return &jskernel.Result{StructuredContent: data}, nil
}

// boxDiskUsage sums file sizes under root; boxes exclude generated folders,
// so the walk stays small.
func boxDiskUsage(root string) (int64, error) {
	var total int64
	err := filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.Type().IsRegular() {
			if info, err := d.Info(); err == nil {
				total += info.Size()
			}
		}
		return nil
	})
	if _, statErr := os.Stat(root); statErr != nil {
		return 0, statErr
	}
	return total, err
}
