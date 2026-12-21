// Package jobs runs slow requests in the background. A client asks for a job,
// gets its id at once, and reads the outcome from GET /api/jobs/:id when the
// bus says the job changed. The work belongs to the server, so a client that
// leaves its screen, times out or drops its connection cannot stop it.
//
// Jobs are process-local: a restart forgets them, and a client then sees 404.
package jobs

import (
	"log/slog"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

const (
	StateRunning = "running"
	StateDone    = "done"
)

const (
	// keepFinished is how long an outcome stays readable: long enough for a
	// phone that was asleep when the job ended.
	keepFinished = 30 * time.Minute
	// progressInterval spaces progress events; git prints many per second.
	progressInterval = 500 * time.Millisecond
)

// Outcome is the HTTP reply the synchronous form of the request would have
// given: its status and its JSON body.
type Outcome struct {
	Status int
	Body   any
}

// Job is one background request. Percent is -1 when the work cannot say.
type Job struct {
	ID      string
	Kind    string
	State   string
	Percent int
	Message string
	Outcome Outcome

	key      string
	reported time.Time
}

// Report tells clients how far a running job is.
type Report func(percent int, message string)

type registry struct {
	mu   sync.Mutex
	jobs map[string]*Job
}

var jobs = registry{jobs: map[string]*Job{}}

// Start runs work in the background and returns its job id. A non-empty key
// names work that must not run twice at once: a second Start with the same
// kind and key while the first is running returns the first job's id.
func Start(kind, key string, work func(Report) Outcome) string {
	jobs.mu.Lock()
	if key != "" {
		for _, j := range jobs.jobs {
			if j.Kind == kind && j.key == key && j.State == StateRunning {
				jobs.mu.Unlock()
				return j.ID
			}
		}
	}
	job := &Job{ID: utils.RandomID(), Kind: kind, State: StateRunning, Percent: -1, key: key}
	id := job.ID
	jobs.jobs[id] = job
	jobs.mu.Unlock()

	go func() {
		// A panic ends only this job, as the recover middleware does for a
		// request; its client must still get an outcome.
		outcome := Outcome{Status: 500, Body: map[string]any{"success": false, "error": "The server hit an unexpected error."}}
		defer func() { finish(id, outcome) }()
		defer func() {
			if r := recover(); r != nil {
				slog.Error("background job panicked", "kind", kind, "panic", r)
				crashreport.Report(r)
			}
		}()
		outcome = work(func(percent int, message string) { progress(id, percent, message) })
	}()
	return id
}

// Get returns a copy of a job, or false when the id is unknown or expired.
func Get(id string) (Job, bool) {
	jobs.mu.Lock()
	defer jobs.mu.Unlock()
	job, ok := jobs.jobs[id]
	if !ok {
		return Job{}, false
	}
	return *job, true
}

func progress(id string, percent int, message string) {
	jobs.mu.Lock()
	job, ok := jobs.jobs[id]
	if !ok || (job.Percent == percent && job.Message == message) {
		jobs.mu.Unlock()
		return
	}
	job.Percent, job.Message = percent, message
	due := time.Since(job.reported) >= progressInterval
	if due {
		job.reported = time.Now()
	}
	jobs.mu.Unlock()
	if due {
		events.PublishLive(events.EntityJob, id, events.OpUpdated, "")
	}
}

func finish(id string, outcome Outcome) {
	jobs.mu.Lock()
	job, ok := jobs.jobs[id]
	if ok {
		job.State, job.Outcome = StateDone, outcome
		if outcome.Status >= 400 {
			slog.Warn("background job failed", "kind", job.Kind, "status", outcome.Status)
		}
	}
	jobs.mu.Unlock()
	events.Publish(events.EntityJob, id, events.OpUpdated, "")
	time.AfterFunc(keepFinished, func() {
		jobs.mu.Lock()
		delete(jobs.jobs, id)
		jobs.mu.Unlock()
	})
}
