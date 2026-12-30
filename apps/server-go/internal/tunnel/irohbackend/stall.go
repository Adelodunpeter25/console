//go:build (linux && (amd64 || arm64)) || (darwin && (amd64 || arm64)) || (windows && amd64)

package irohbackend

import (
	"context"
	"runtime"
	"runtime/debug"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

const (
	stallTick = 100 * time.Millisecond
	// stallLate is how late a tick must be to count: ordinary scheduling
	// noise stays well under it.
	stallLate = 500 * time.Millisecond
)

// watchStalls logs each time this process wakes up much later than it asked
// to. A frozen process (a long garbage collection, a stuck thread) fails every
// dial of the local server at once; the log line says whether that happened
// and what the runtime was doing.
func (m *Manager) watchStalls(ctx context.Context, done <-chan struct{}) {
	defer crashreport.Recover()
	tick := time.NewTicker(stallTick)
	defer tick.Stop()
	last := time.Now()
	for {
		select {
		case <-ctx.Done():
			return
		case <-done:
			return
		case <-tick.C:
			// The tick carries the time it was due, not the time it ran.
			now := time.Now()
			late := now.Sub(last) - stallTick
			began := last
			last = now
			if late < stallLate {
				continue
			}
			collections, pause, longest := gcSince(began)
			var mem runtime.MemStats
			runtime.ReadMemStats(&mem)
			m.log().Warn("server stalled",
				"late", late.Round(time.Millisecond).String(),
				"goroutines", runtime.NumGoroutine(),
				"dialsInFlight", m.dialsInFlight.Load(),
				"gcRuns", collections,
				"gcPause", pause.Round(time.Microsecond).String(),
				"gcLongestPause", longest.Round(time.Microsecond).String(),
				"heapMB", mem.HeapAlloc>>20,
				"sysMB", mem.Sys>>20,
			)
		}
	}
}

// gcSince totals the garbage collections that finished after since.
func gcSince(since time.Time) (runs int, total, longest time.Duration) {
	var stats debug.GCStats
	debug.ReadGCStats(&stats)
	for i, end := range stats.PauseEnd {
		if end.Before(since) {
			break
		}
		runs++
		pause := stats.Pause[i]
		total += pause
		longest = max(longest, pause)
	}
	return runs, total, longest
}
