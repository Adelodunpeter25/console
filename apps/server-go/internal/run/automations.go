// Automation scanner: wakes sessions whose scheduled prompt is due. A fire is
// a tagged prompt on the owning session (start now when idle, queue when
// busy), so it appears in the thread with full context.
package run

import (
	"errors"
	"log/slog"
	"slices"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/automations"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// AutomationScanInterval is how often due schedules are swept. A fire is at
// most one tick late, which is fine for minute-scale schedules.
const AutomationScanInterval = 15 * time.Second

const maxTransientAutomationFailures = 3

// SetAutomations attaches the automation store backing the console.automation
// tools and the scanner (nil-safe: without it the tools report unavailable).
func (s *Service) SetAutomations(store *automations.Service) {
	s.mu.Lock()
	s.automations = store
	manager := s.consoleManager
	s.mu.Unlock()
	if manager != nil {
		manager.SetAutomations(store)
	}
}

func (s *Service) automationStore() *automations.Service {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.automations
}

// StartAutomationScanner runs an immediate sweep and then sweeps due
// automations every AutomationScanInterval until the returned stop func is
// called.
func (s *Service) StartAutomationScanner() func() {
	stop := make(chan struct{})
	done := make(chan struct{})
	var once sync.Once
	failures := map[string]int{}

	go func() {
		defer crashreport.Recover()
		defer close(done)
		s.fireDueAutomations(time.Now(), failures)
		s.wakeExpiredSnoozes()
		ticker := time.NewTicker(AutomationScanInterval)
		defer ticker.Stop()
		for {
			select {
			case <-stop:
				return
			case <-ticker.C:
				s.fireDueAutomations(time.Now(), failures)
				s.wakeExpiredSnoozes()
			}
		}
	}()

	return func() {
		once.Do(func() {
			close(stop)
			<-done
		})
	}
}

func (s *Service) fireDueAutomations(now time.Time, failures map[string]int) {
	store := s.automationStore()
	if store == nil {
		return
	}
	ids, err := store.DueIDs(now)
	if err != nil {
		slog.Warn("automation scan failed", "error", err)
		return
	}
	for _, id := range ids {
		// Re-check inside the loop: a fire may take a while and the row can
		// be paused or deleted meanwhile.
		current, err := store.Get(id)
		if err != nil || current == nil || current.Status != automations.StatusActive || current.NextRunAt > now.Unix() {
			continue
		}
		var fireErr error
		if s.waitsInQueue(current.SessionID, current.Prompt) {
			// Once is enough while the chat waits for the user.
		} else if _, err := s.promptSessionWithSource(current.SessionID, current.Prompt, "automation", "", "", "", "", ""); err != nil {
			if errors.As(err, new(*remote.MoveError)) {
				// It is due again wherever the chat ends up.
				continue
			}
			if errors.Is(err, ErrNoSession) {
				fireErr = err
			} else {
				failures[current.ID]++
				slog.Warn("automation fire failed", "automation", current.ID, "attempt", failures[current.ID], "error", err)
				if failures[current.ID] < maxTransientAutomationFailures {
					continue
				}
				fireErr = err
			}
		}
		delete(failures, current.ID)
		if err := store.AfterFire(current.ID, fireErr, now); err != nil {
			slog.Warn("automation post-fire update failed", "automation", current.ID, "error", err)
		} else if fireErr == nil {
			slog.Info("automation fired", "automation", current.ID, "session", current.SessionID, "kind", current.Kind)
		}
	}
}

// waitsInQueue reports whether text is queued already in a session that waits for
// the user.
func (s *Service) waitsInQueue(sessionID, text string) bool {
	if !s.needsAnswer(sessionID) {
		return false
	}
	queue, err := s.sessions.ListQueuedPrompts(sessionID)
	return err == nil && slices.ContainsFunc(queue, func(qp types.QueuedPrompt) bool { return qp.Source != "" && qp.Prompt == text })
}
