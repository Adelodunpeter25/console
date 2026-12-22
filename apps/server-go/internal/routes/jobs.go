// Background jobs (GET /api/jobs/:id). A slow POST sent with ?async=1 answers
// 202 {"success": true, "job": id} at once; the job's `response` is then the
// exact reply the plain POST would have given, with its status beside it.
package routes

import (
	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jobs"
)

func RegisterJobRoutes(app *fiber.App) {
	app.Get("/api/jobs/:id", func(c fiber.Ctx) error {
		job, ok := jobs.Get(c.Params("id"))
		if !ok {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "The server restarted before this finished. Try again."})
		}
		data := fiber.Map{"id": job.ID, "kind": job.Kind, "state": job.State, "message": job.Message}
		if job.Percent >= 0 {
			data["percent"] = job.Percent
		}
		if job.State == jobs.StateDone {
			data["status"] = job.Outcome.Status
			data["response"] = job.Outcome.Body
		}
		return c.JSON(fiber.Map{"success": true, "data": data})
	})
}

// runOrStart answers with work's outcome, or starts it as a job when the
// client asked for one. work must not touch the request: it can outlive it.
func runOrStart(c fiber.Ctx, kind, key string, work func(jobs.Report) jobs.Outcome) error {
	if c.Query("async") == "" {
		out := work(func(int, string) {})
		return c.Status(out.Status).JSON(out.Body)
	}
	return c.Status(fiber.StatusAccepted).JSON(fiber.Map{"success": true, "job": jobs.Start(kind, key, work)})
}

func jobOK(data any) jobs.Outcome {
	return jobs.Outcome{Status: fiber.StatusOK, Body: fiber.Map{"success": true, "data": data}}
}

func jobFailed(status int, err error) jobs.Outcome {
	return jobs.Outcome{Status: status, Body: fiber.Map{"success": false, "error": err.Error()}}
}
