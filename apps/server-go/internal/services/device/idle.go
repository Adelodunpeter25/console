package device

import (
	"context"
	"log/slog"
	"time"

	"github.com/Adelodunpeter25/sim-go/sdk"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

var idleCheckEvery = time.Minute

// Used records that somebody or an agent used a device.
func (s *Service) Used(id string) {
	s.mu.Lock()
	s.used[id] = time.Now()
	s.mu.Unlock()
}

// ShutdownUnused powers off devices once they were unused for as long as after
// returns; zero means never. Time in which busy is true counts as use: a build
// or a test may drive a device without the server. Only devices this server
// started while the setting was on count, never one the user opened.
func (s *Service) ShutdownUnused(after func() time.Duration, busy func() bool) {
	ctx, cancel := context.WithCancel(context.Background())
	s.mu.Lock()
	s.stop, s.shutdownAfter = cancel, after
	s.mu.Unlock()
	go func() {
		defer crashreport.Recover()
		tick := time.NewTicker(idleCheckEvery)
		defer tick.Stop()
		var lastBusy time.Time
		for {
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
			}
			if busy() {
				lastBusy = time.Now()
			}
			s.shutdownUnused(ctx, after(), time.Since(lastBusy))
		}
	}()
}

func (s *Service) shutdownUnused(ctx context.Context, limit, quiet time.Duration) {
	s.mu.Lock()
	if limit <= 0 {
		clear(s.booted)
	}
	started := len(s.booted)
	s.mu.Unlock()
	if started == 0 {
		return
	}
	devs, err := s.Devices(ctx)
	if err != nil {
		return
	}
	s.forgetStopped(devs)
	if quiet < limit {
		return
	}
	for _, d := range devs {
		if deviceState(d) != "booted" || !s.unused(d, limit) {
			continue
		}
		slog.Info("shutting down an unused device", "device", d.Name, "unused_for", limit.String())
		if err := s.Shutdown(ctx, d.Platform, d.ID); err != nil {
			slog.Warn("could not shut down an unused device", "device", d.Name, "error", err)
		}
	}
}

// forgetStopped drops the devices that no longer run: whoever starts one again
// may be the user.
func (s *Service) forgetStopped(devs []sdk.Device) {
	running := map[string]bool{}
	for _, d := range devs {
		if deviceState(d) != "shutdown" {
			running[d.ID], running[d.Name] = true, true
		}
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	for id := range s.booted {
		if !running[id] {
			delete(s.booted, id)
		}
	}
}

func (s *Service) unused(d sdk.Device, limit time.Duration) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.booted[d.ID] && !s.booted[d.Name] {
		return false
	}
	for _, id := range []string{d.ID, d.Name} {
		if time.Since(s.used[id]) < limit {
			return false
		}
		if l, ok := s.live[d.Platform+":"+id]; ok && l.watched() {
			return false
		}
	}
	return true
}

func (l *live) watched() bool {
	l.mu.Lock()
	defer l.mu.Unlock()
	return len(l.viewers) > 0
}
