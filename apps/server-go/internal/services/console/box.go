// console.box: inspect the calling session's box (an isolated copy of the
// project). Read-only on purpose: lifecycle stays with the UI.
package console

import (
	"context"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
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
		usage, top, err := boxDiskUsage(box.Path)
		if err != nil {
			return nil, err
		}
		out["usage_bytes"] = usage
		out["usage"] = utils.HumanBytes(int(usage))
		out["top_dirs"] = top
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

// boxDiskUsage sums file sizes under root in one walk. It also returns the
// three largest top-level entries (files and directories), so an agent can
// see what is eating space without walking the box itself.
func boxDiskUsage(root string) (int64, []map[string]any, error) {
	if _, statErr := os.Stat(root); statErr != nil {
		return 0, nil, statErr
	}
	var total int64
	top := make(map[string]int64)
	err := filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if !d.Type().IsRegular() {
			return nil
		}
		info, err := d.Info()
		if err != nil {
			return nil // racing a delete must not abort the walk
		}
		total += info.Size()
		if rel, err := filepath.Rel(root, path); err == nil && rel != "." {
			name := rel
			if i := strings.IndexByte(rel, filepath.Separator); i > 0 {
				name = rel[:i]
			}
			top[name] += info.Size()
		}
		return nil
	})
	if err != nil {
		return total, nil, err
	}
	names := make([]string, 0, len(top))
	for name := range top {
		names = append(names, name)
	}
	sort.Slice(names, func(i, j int) bool { return top[names[i]] > top[names[j]] })
	if len(names) > 3 {
		names = names[:3]
	}
	out := make([]map[string]any, len(names))
	for i, name := range names {
		out[i] = map[string]any{"name": name, "bytes": top[name], "size": utils.HumanBytes(int(top[name]))}
	}
	return total, out, nil
}
