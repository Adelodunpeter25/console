// Pull-request routes (/api/pull-requests/*): list, detail, changed files,
// one file's diff, and the writes (create, update, merge, comment). The
// response payloads are the canonical console.v1 pull-request types with
// the presentation fields the server computed (checks_state, merge_state,
// status_label); clients only render. Error status codes map the provider's
// error vocabulary so each failure says what to do about it.
package routes

import (
	"errors"
	pullrequest "github.com/Adelodunpeter25/console/apps/server-go/internal/services/pull_request"
	"github.com/MoeForge/moego/json"
	"net/http"
	"strconv"

	"github.com/gofiber/fiber/v3"
	"google.golang.org/protobuf/proto"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	prv "github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
)

func RegisterPullRequestRoutes(app *fiber.App, svc *pullrequest.Service) {
	fail := func(c fiber.Ctx, err error) error {
		return c.Status(prStatusFor(err)).JSON(fiber.Map{"success": false, "error": err.Error()})
	}
	ok := func(c fiber.Ctx, msg proto.Message) error {
		raw, err := protoMarshal.Marshal(msg)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	}

	// GET /api/pull-requests?scope=mine|review|repo&state=&project_id=&draft=&head=&base=&author=&cursor=
	app.Get("/api/pull-requests", func(c fiber.Ctx) error {
		list, err := svc.List(c.Context(),
			c.Query("scope", "mine"), c.Query("state", "open"),
			c.Query("project_id"), c.Query("draft"),
			c.Query("head"), c.Query("base"), c.Query("author"), c.Query("cursor"))
		if err != nil {
			return fail(c, err)
		}
		return ok(c, list)
	})

	app.Get("/api/pull-requests/:owner/:repo/:number", func(c fiber.Ctx) error {
		number, err := prNumber(c)
		if err != nil {
			return fail(c, err)
		}
		detail, err := svc.Detail(c.Context(), c.Params("owner"), c.Params("repo"), number)
		if err != nil {
			return fail(c, err)
		}
		linked, err := svc.LinkedSessions(c.Params("owner"), c.Params("repo"), number)
		if err != nil {
			return fail(c, err)
		}
		copyDetail := proto.Clone(detail).(*consolev1.PullRequestDetail)
		copyDetail.LinkedSessions = linked
		return ok(c, copyDetail)
	})

	// GET /api/pull-requests/:owner/:repo/:number/comments?before=<cursor> —
	// one page of discussion comments, oldest first; the detail carries the
	// newest page and its cursor.
	app.Get("/api/pull-requests/:owner/:repo/:number/comments", func(c fiber.Ctx) error {
		number, err := prNumber(c)
		if err != nil {
			return fail(c, err)
		}
		page, err := svc.Comments(c.Context(), c.Params("owner"), c.Params("repo"), number, c.Query("before"))
		if err != nil {
			return fail(c, err)
		}
		return ok(c, page)
	})

	// GET /api/pull-requests/:owner/:repo/:number/threads?path= — inline
	// review conversations on lines of the changed files; path narrows to one
	// file.
	app.Get("/api/pull-requests/:owner/:repo/:number/threads", func(c fiber.Ctx) error {
		number, err := prNumber(c)
		if err != nil {
			return fail(c, err)
		}
		threads, err := svc.Threads(c.Context(), c.Params("owner"), c.Params("repo"), number, c.Query("path"))
		if err != nil {
			return fail(c, err)
		}
		return ok(c, threads)
	})

	// GET /api/pull-requests/:owner/:repo/:number/files?cursor= — one page of the
	// changed files; the response carries the cursor for the next page.
	app.Get("/api/pull-requests/:owner/:repo/:number/files", func(c fiber.Ctx) error {
		number, err := prNumber(c)
		if err != nil {
			return fail(c, err)
		}
		files, err := svc.Files(c.Context(), c.Params("owner"), c.Params("repo"), number, c.Query("cursor"))
		if err != nil {
			return fail(c, err)
		}
		return ok(c, files)
	})

	// GET /api/pull-requests/:owner/:repo/:number/files/*path — one file's
	// unified diff for the existing diff viewers.
	app.Get("/api/pull-requests/:owner/:repo/:number/files/*", func(c fiber.Ctx) error {
		number, err := prNumber(c)
		if err != nil {
			return fail(c, err)
		}
		diff, err := svc.FileDiff(c.Context(), c.Params("owner"), c.Params("repo"), number, c.Params("*"))
		if err != nil {
			return fail(c, err)
		}
		return ok(c, diff)
	})

	// POST /api/pull-requests — create (draft defaults to true when the
	// body does not say otherwise).
	app.Post("/api/pull-requests", func(c fiber.Ctx) error {
		var req consolev1.CreatePullRequestRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &req); err != nil {
			return fail(c, errors.New("Could not read the request body."))
		}
		resp, err := svc.Create(c.Context(), &req)
		if err != nil {
			return fail(c, err)
		}
		return ok(c, resp)
	})

	// PATCH /api/pull-requests/:owner/:repo/:number — title/body/base,
	// state, or ready/draft; the refreshed detail comes back.
	app.Patch("/api/pull-requests/:owner/:repo/:number", func(c fiber.Ctx) error {
		number, err := prNumber(c)
		if err != nil {
			return fail(c, err)
		}
		var req consolev1.UpdatePullRequestRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &req); err != nil {
			return fail(c, errors.New("Could not read the request body."))
		}
		req.Owner, req.Repo, req.Number = c.Params("owner"), c.Params("repo"), number
		resp, err := svc.Update(c.Context(), &req)
		if err != nil {
			return fail(c, err)
		}
		return ok(c, resp)
	})

	app.Post("/api/pull-requests/:owner/:repo/:number/merge", func(c fiber.Ctx) error {
		number, err := prNumber(c)
		if err != nil {
			return fail(c, err)
		}
		var req consolev1.MergePullRequestRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &req); err != nil {
			return fail(c, errors.New("Could not read the request body."))
		}
		req.Owner, req.Repo, req.Number = c.Params("owner"), c.Params("repo"), number
		resp, err := svc.Merge(c.Context(), &req)
		var deleteErr *pullrequest.MergeBranchDeleteError
		if errors.As(err, &deleteErr) {
			raw, mErr := protoMarshal.Marshal(resp)
			if mErr != nil {
				return fail(c, err)
			}
			return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw), "warning": deleteErr.Error()})
		}
		if err != nil {
			return fail(c, err)
		}
		return ok(c, resp)
	})

	app.Post("/api/pull-requests/:owner/:repo/:number/comments", func(c fiber.Ctx) error {
		number, err := prNumber(c)
		if err != nil {
			return fail(c, err)
		}
		var req consolev1.CreateCommentRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &req); err != nil {
			return fail(c, errors.New("Could not read the request body."))
		}
		req.Owner, req.Repo, req.Number = c.Params("owner"), c.Params("repo"), number
		resp, err := svc.Comment(c.Context(), &req)
		if err != nil {
			return fail(c, err)
		}
		return ok(c, resp)
	})

	// Session ↔ PR links. Reads are live summaries; unlinks leave a tombstone.
	h := app.Group("/api/sessions/:id/pull-requests")

	h.Get("/", func(c fiber.Ctx) error {
		links, err := svc.SessionPullRequests(c.Context(), c.Params("id"))
		if err != nil {
			return fail(c, err)
		}
		return ok(c, links)
	})

	h.Post("/", func(c fiber.Ctx) error {
		var req consolev1.LinkPullRequestRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &req); err != nil {
			return fail(c, errors.New("Could not read the request body."))
		}
		link, err := svc.LinkPR(c.Context(), c.Params("id"), req.GetOwner(), req.GetRepo(), req.GetNumber())
		if err != nil {
			return fail(c, err)
		}
		return ok(c, link)
	})

	h.Delete("/:owner/:repo/:number", func(c fiber.Ctx) error {
		number, err := prNumber(c)
		if err != nil {
			return fail(c, err)
		}
		removed, err := svc.UnlinkPR(c.Params("id"), c.Params("owner"), c.Params("repo"), number)
		if err != nil {
			return fail(c, err)
		}
		return ok(c, &consolev1.UnlinkPullRequestResponse{Unlinked: removed})
	})
}

// prNumber parses the PR route parameter.
func prNumber(c fiber.Ctx) (uint32, error) {
	n, err := strconv.ParseUint(c.Params("number"), 10, 32)
	if err != nil || n == 0 {
		return 0, errors.New("Pull request number must be a positive integer.")
	}
	return uint32(n), nil
}

// prStatusFor maps the provider's error vocabulary onto status codes so
// each failure says what to do about it.
func prStatusFor(err error) int {
	var rateLimited *prv.RateLimitError
	var validation *prv.ValidationError
	switch {
	case errors.As(err, &rateLimited):
		return http.StatusTooManyRequests
	case errors.As(err, &validation):
		return http.StatusUnprocessableEntity
	case errors.Is(err, prv.ErrTokenRejected):
		return http.StatusUnauthorized
	case errors.Is(err, prv.ErrMissingScope):
		return http.StatusForbidden
	case errors.Is(err, prv.ErrNotFound):
		return http.StatusNotFound
	case errors.Is(err, prv.ErrConflict):
		return http.StatusConflict
	case errors.Is(err, prv.ErrNotConnected):
		return http.StatusBadRequest
	case errors.Is(err, prv.ErrUnreachable):
		return http.StatusBadGateway
	default:
		return http.StatusBadRequest
	}
}
