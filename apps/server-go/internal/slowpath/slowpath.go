// Package slowpath reports unusually slow SSE operations to Sentry. Reports
// carry fixed labels and numeric measurements only: no payloads, URLs, or
// identifiers from the run that was slow.
package slowpath

import (
	"sync"
	"time"

	"github.com/getsentry/sentry-go"
)

const (
	firstFrameThreshold = 2 * time.Second
	decodeThreshold     = time.Second
	writeThreshold      = time.Second
	cooldown            = 10 * time.Minute
)

// Source is the fixed name of the code path being watched. It becomes a Sentry
// tag, so callers use a constant rather than a request value.
type Source string

const (
	SourceCodex       Source = "codex"
	SourceOpencode    Source = "opencode"
	SourceAntigravity Source = "antigravity"
	SourceClaude      Source = "claude"
	SourceEventBus    Source = "event-bus"
	SourceRun         Source = "run"
	SourceOutbound    Source = "outbound"
)

// Watch measures one stream without retaining anything it reads.
type Watch struct {
	started       time.Time
	lastFrame     time.Time
	first         time.Duration
	longestGap    time.Duration
	slowestDecode time.Duration
	slowestWrite  time.Duration
	frames        int
}

func Begin() *Watch {
	now := time.Now()
	return &Watch{started: now, lastFrame: now}
}

func (w *Watch) Frame() {
	now := time.Now()
	if w.frames == 0 {
		w.first = now.Sub(w.started)
	} else if gap := now.Sub(w.lastFrame); gap > w.longestGap {
		w.longestGap = gap
	}
	w.lastFrame = now
	w.frames++
}

func (w *Watch) Decode(d time.Duration) {
	if d > w.slowestDecode {
		w.slowestDecode = d
	}
}

func (w *Watch) Write(d time.Duration) {
	if d > w.slowestWrite {
		w.slowestWrite = d
	}
}

func (w *Watch) Finish(source Source, operation string) {
	// An idle stream with no data frames is expected; its whole lifetime is
	// not a slow first frame.
	if w.frames == 0 {
		return
	}
	elapsed := time.Since(w.started)
	// Quiet gaps between frames are expected on live streams. They stay in
	// the report as context but do not make a stream slow on their own.
	if w.first <= firstFrameThreshold &&
		w.slowestDecode <= decodeThreshold &&
		w.slowestWrite <= writeThreshold {
		return
	}
	report(source, operation, elapsed, w)
}

var (
	mu   sync.Mutex
	last = make(map[string]time.Time)
)

func report(source Source, operation string, elapsed time.Duration, w *Watch) {
	key := string(source) + "|" + operation
	now := time.Now()
	mu.Lock()
	if previous, ok := last[key]; ok && now.Sub(previous) < cooldown {
		mu.Unlock()
		return
	}
	last[key] = now
	mu.Unlock()

	// The Go SDK has no Extra field; measurements belong in their own context
	// so the event message and its grouping stay fixed.
	sentry.CurrentHub().CaptureEvent(&sentry.Event{
		Message: "slow SSE path",
		Level:   sentry.LevelWarning,
		Tags: map[string]string{
			"source":    string(source),
			"operation": operation,
		},
		Contexts: map[string]sentry.Context{
			"slow": {
				"duration_ms":       elapsed.Milliseconds(),
				"first_frame_ms":    w.first.Milliseconds(),
				"longest_gap_ms":    w.longestGap.Milliseconds(),
				"slowest_decode_ms": w.slowestDecode.Milliseconds(),
				"slowest_write_ms":  w.slowestWrite.Milliseconds(),
				"frames":            w.frames,
			},
		},
	})
}
