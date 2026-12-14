// Git routes (/api/git/*).
//
// Eighth domain on the shared protobuf schema. Status, diff, branches, and
// checkout payloads are built from console.v1 generated types; the watch
// stream keeps its snapshot-per-frame behavior with proto bytes. Status
// codes stay plain strings and numstat counts narrow to uint32, so numbers
// stay numbers. Canonical omissions apply (false staged/clean, empty lists,
// empty diff path) where the old code emitted zeros.
package routes

import (
	"fmt"
	"github.com/MoeForge/moego/json"
	"strconv"
	"time"

	"github.com/gofiber/fiber/v2"
	"google.golang.org/protobuf/proto"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	diffsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/diff"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
)

// gitStatusDebounce is the minimum gap between status recomputations pushed
// to a watch stream.
const gitStatusDebounce = 1500 * time.Millisecond

// pageLimit reads the 'limit' query parameter, leaving 0 for the service to
// default.
func pageLimit(c *fiber.Ctx) (int, error) {
	raw := c.Query("limit")
	if raw == "" {
		return 0, nil
	}
	parsed, err := strconv.Atoi(raw)
	if err != nil {
		return 0, fmt.Errorf("Query parameter 'limit' must be a number.")
	}
	return parsed, nil
}

func RegisterGitRoutes(app *fiber.App, git *gitsvc.GitService, watch *fs.FsWatchService) {
	h := app.Group("/api/git")

	okProto := func(c *fiber.Ctx, msg proto.Message) error {
		raw, err := protoMarshal.Marshal(msg)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	}
	fail := func(c *fiber.Ctx, err error) error {
		return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": err.Error()})
	}

	h.Get("/status", func(c *fiber.Ctx) error {
		repoPath := c.Query("path")
		if repoPath == "" {
			return fail(c, fmt.Errorf("Query parameter 'path' is required."))
		}
		return okProto(c, services.GitSummaryToProto(git.GetGitStatus(repoPath)))
	})

	// GET /api/git/status/watch — SSE snapshots on subscribe + debounced fs changes.
	h.Get("/status/watch", func(c *fiber.Ctx) error {
		repoPath := c.Query("path")
		if repoPath == "" {
			return fail(c, fmt.Errorf("Query parameter 'path' is required."))
		}
		watch.Watch(repoPath)
		return streamSSE(c, func(sse *sseStream) {
			events := watch.Subscribe(repoPath)
			defer watch.Unsubscribe(events)

			// A send error means the client is gone; stop instead of running
			// git for a dead stream until the next ping notices.
			sendStatus := func() error {
				summary, err := protoMarshal.Marshal(services.GitSummaryToProto(git.GetGitStatus(repoPath)))
				if err != nil {
					return nil
				}
				return sse.Send("gitStatus", string(summary))
			}
			if err := sendStatus(); err != nil {
				return
			}

			// Leading-edge throttle: the first change schedules one refresh
			// gitStatusDebounce later and further changes in that window fold
			// into it. Builds and pushes emit events continuously, so a trailing
			// debounce that resets on each one would never fire, and a short one
			// would spawn git constantly.
			debounce := time.NewTimer(gitStatusDebounce)
			debounce.Stop()
			pending := false
			ticker := time.NewTicker(15 * time.Second)
			defer ticker.Stop()
			for {
				select {
				case <-sse.Done():
					return
				case <-events:
					if !pending {
						pending = true
						debounce.Reset(gitStatusDebounce)
					}
				case <-debounce.C:
					pending = false
					if err := sendStatus(); err != nil {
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

	// GET /api/git/diff — working-tree, or one commit's patch when commit is set.
	// The repo comes from 'repoPath' (or 'cwd'); 'path' is always the file.
	h.Get("/diff", func(c *fiber.Ctx) error {
		repoPath := c.Query("repoPath")
		if repoPath == "" {
			repoPath = c.Query("cwd")
		}
		filePath := c.Query("path")
		commit := c.Query("commit")
		if repoPath == "" && filePath == "" {
			return fail(c, fmt.Errorf("Query parameter 'repoPath' (or 'path') is required."))
		}
		if commit != "" {
			if repoPath == "" {
				return fail(c, fmt.Errorf("Query parameter 'repoPath' is required with 'commit'."))
			}
			diff, err := git.GetCommitDiff(repoPath, commit, filePath)
			if err != nil {
				return fail(c, err)
			}
			return okProto(c, &consolev1.GitDiffResponse{
				Path: filePath, Diff: diff, CommitSha: proto.String(commit),
				ParsedDiff: diffsvc.DiffText(diff),
			})
		}
		diff, err := git.GetDiff(repoPath, filePath)
		if err != nil {
			return fail(c, err)
		}
		return okProto(c, &consolev1.GitDiffResponse{Path: filePath, Diff: diff, ParsedDiff: diffsvc.DiffText(diff)})
	})

	// GET /api/git/log?path=&limit=&before=&q=
	// One page of HEAD's history, newest first. Before is the sha to resume
	// from (see ListCommits for why it is a sha and not an offset); q filters by
	// commit message.
	h.Get("/log", func(c *fiber.Ctx) error {
		repoPath := c.Query("path")
		if repoPath == "" {
			return fail(c, fmt.Errorf("Query parameter 'path' is required."))
		}
		limit, err := pageLimit(c)
		if err != nil {
			return fail(c, err)
		}
		return okProto(c, services.GitCommitsToProto(
			git.ListCommits(repoPath, limit, c.Query("before"), c.Query("q")),
		))
	})

	// GET /api/git/log/watch — SSE commit log: a snapshot on subscribe, then
	// one more whenever git metadata changes (commit, checkout, reset, fetch).
	//
	// Commit history is what makes a manual refresh feel necessary: a new commit
	// appears nowhere until something asks again. The fs watcher already fires
	// on .git/HEAD, .git/refs/heads and packed-refs — the same signals the status
	// stream rides — so the picker can be live for the cost of one subscription.
	h.Get("/log/watch", func(c *fiber.Ctx) error {
		repoPath := c.Query("path")
		if repoPath == "" {
			return fail(c, fmt.Errorf("Query parameter 'path' is required."))
		}
		limit, err := pageLimit(c)
		if err != nil {
			return fail(c, err)
		}
		// The stream always carries the first page of the unfiltered log: its
		// job is "history changed at the top", and the client merges by sha.
		// Honouring a deep cursor here would re-send the whole loaded tail on
		// every commit event.
		watch.Watch(repoPath)
		return streamSSE(c, func(sse *sseStream) {
			events := watch.Subscribe(repoPath)
			defer watch.Unsubscribe(events)

			sendLog := func() error {
				raw, err := protoMarshal.Marshal(services.GitCommitsToProto(git.ListCommits(repoPath, limit, "", "")))
				if err != nil {
					return nil
				}
				return sse.Send("gitCommits", string(raw))
			}
			if err := sendLog(); err != nil {
				return
			}

			// Same leading-edge throttle as the status stream, for the same
			// reason: a rebase or a batch of commits emits a burst of metadata
			// events, and one trailing reset would never fire during it.
			debounce := time.NewTimer(gitStatusDebounce)
			debounce.Stop()
			pending := false
			ticker := time.NewTicker(15 * time.Second)
			defer ticker.Stop()
			for {
				select {
				case <-sse.Done():
					return
				case <-events:
					if !pending {
						pending = true
						debounce.Reset(gitStatusDebounce)
					}
				case <-debounce.C:
					pending = false
					if err := sendLog(); err != nil {
						return
					}
				case <-ticker.C:
					if err := sse.Ping(); err != nil {
						return
					}
				}
			}
		})
	})

	// GET /api/git/commit-files — the files one commit touched.
	h.Get("/commit-files", func(c *fiber.Ctx) error {
		repoPath := c.Query("path")
		if repoPath == "" {
			return fail(c, fmt.Errorf("Query parameter 'path' is required."))
		}
		commit := c.Query("commit")
		if commit == "" {
			return fail(c, fmt.Errorf("Query parameter 'commit' is required."))
		}
		files, err := git.GetCommitFiles(repoPath, commit)
		if err != nil {
			return fail(c, err)
		}
		return okProto(c, services.GitCommitFilesToProto(files))
	})

	h.Get("/branches", func(c *fiber.Ctx) error {
		repoPath := c.Query("path")
		if repoPath == "" {
			return fail(c, fmt.Errorf("Query parameter 'path' is required."))
		}
		summary := git.ListBranches(repoPath)
		out := &consolev1.GitBranchesResponse{IsGitRepository: summary.IsGitRepository}
		for _, b := range summary.Branches {
			out.Branches = append(out.Branches, &consolev1.GitBranchInfo{Name: b.Name, Current: b.Current, Remote: b.Remote})
		}
		return okProto(c, out)
	})

	h.Post("/checkout", func(c *fiber.Ctx) error {
		var body consolev1.GitCheckoutRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &body); err != nil {
			return fail(c, fmt.Errorf("Invalid body."))
		}
		if body.Branch == "" {
			return fail(c, fmt.Errorf("Field 'branch' is required."))
		}
		if body.Path == "" {
			return fail(c, fmt.Errorf("Field 'path' is required."))
		}
		if err := git.CheckoutBranch(body.Path, body.Branch); err != nil {
			return fail(c, err)
		}
		return okProto(c, &consolev1.GitCheckoutResponse{Branch: body.Branch})
	})
}
