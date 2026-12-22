// Project branches stream (GET /api/projects/branches/watch): one SSE
// connection carrying the checked-out branch of every project on this server,
// in place of one git status stream per project. Clients reopen it when their
// project list changes.
package routes

import (
	"context"
	"os"
	"time"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func RegisterProjectBranchRoutes(app *fiber.App, projects *projectssvc.ProjectService, watch *fs.FsWatchService) {
	app.Get("/api/projects/branches/watch", func(c fiber.Ctx) error {
		list, err := projects.List()
		if err != nil {
			return fail400(c, err)
		}
		return streamSSE(c, func(sse *sseStream) {
			ctx, cancel := context.WithCancel(sse.Context())
			defer cancel()
			changed := make(chan types.ProjectInfo)
			for _, p := range list {
				if _, err := os.Stat(p.Path); err != nil {
					continue
				}
				watch.Watch(p.Path)
				events := watch.Subscribe(p.Path)
				defer watch.Unsubscribe(events)
				go forwardProjectChanges(ctx, p, events, changed)
			}

			sent := map[string]string{}
			ticker := time.NewTicker(15 * time.Second)
			defer ticker.Stop()
			if err := sse.Send("ping", ""); err != nil {
				return
			}
			for {
				select {
				case <-ctx.Done():
					return
				case p := <-changed:
					branch := gitsvc.CurrentBranch(p.Path)
					if old, ok := sent[p.ID]; branch == "" || (ok && old == branch) {
						continue
					}
					sent[p.ID] = branch
					if err := sse.Send("branch", mustJSON(fiber.Map{"projectId": p.ID, "branch": branch})); err != nil {
						return
					}
				case <-ticker.C:
					if err := sse.Send("ping", ""); err != nil {
						return
					}
				}
			}
		})
	})
}

// forwardProjectChanges reports p once at the start, then at most once per
// gitStatusDebounce while its files change: a build emits events constantly,
// and each report runs git.
func forwardProjectChanges(ctx context.Context, p types.ProjectInfo, events <-chan types.FsChangeEvent, out chan<- types.ProjectInfo) {
	defer crashreport.Recover()
	for {
		select {
		case out <- p:
		case <-ctx.Done():
			return
		}
		select {
		case <-events:
		case <-ctx.Done():
			return
		}
		select {
		case <-time.After(gitStatusDebounce):
		case <-ctx.Done():
			return
		}
		// Everything that arrived while waiting is covered by the next report.
		for drained := false; !drained; {
			select {
			case <-events:
			default:
				drained = true
			}
		}
	}
}
