package simuse

import (
	"context"
	"errors"
	"fmt"
	"time"

	"github.com/Adelodunpeter25/sim-go/sdk"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

var (
	bootTimeout = 5 * time.Minute
	// bootForeground is how long sim.boot blocks before handing the boot to
	// the background and waking the session when it finishes.
	bootForeground = 10 * time.Second
)

// bootOp is one in-flight boot, shared so a second sim.boot of the same
// device joins it instead of starting another.
type bootOp struct {
	done     chan struct{}
	cancel   context.CancelFunc
	err      error
	finished bool
	workID   string
	owner    string
	label    string
}

func (r *Runtime) Boot(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	platform, err := requireStr(args, "platform")
	if err != nil {
		return nil, err
	}
	id, err := requireStr(args, "id")
	if err != nil {
		return nil, err
	}
	c, err := r.sdkClient()
	if err != nil {
		return nil, err
	}
	if booted, err := c.IsBooted(ctx, platform, id); err == nil && booted {
		return marshalResult(map[string]any{"booted": true, "note": "already booted"})
	}
	m := r.manager
	key := platform + ":" + id
	m.mu.Lock()
	op, joined := m.booting[key]
	if !joined {
		bctx, cancel := context.WithTimeout(context.Background(), bootTimeout)
		op = &bootOp{done: make(chan struct{}), cancel: cancel, label: key}
		m.booting[key] = op
		go func() {
			defer crashreport.Recover()
			defer cancel()
			err := c.BootWith(bctx, platform, id, sdk.BootOptions{Slim: true})
			m.finishBoot(key, op, err)
		}()
	}
	m.mu.Unlock()

	timer := time.NewTimer(bootForeground)
	defer timer.Stop()
	select {
	case <-op.done:
		return bootResult(op)
	case <-ctx.Done():
		return nil, ctx.Err()
	case <-timer.C:
	}
	return r.promoteBoot(op, key)
}

func bootResult(op *bootOp) (*jskernel.Result, error) {
	if op.err != nil {
		return nil, fmt.Errorf("boot failed: %w", op.err)
	}
	return marshalResult(map[string]any{"booted": true})
}

func (m *Manager) finishBoot(key string, op *bootOp, err error) {
	m.mu.Lock()
	op.err, op.finished = err, true
	workID, owner := op.workID, op.owner
	delete(m.booting, key)
	m.mu.Unlock()
	close(op.done)
	if workID == "" {
		return
	}
	work := m.backgroundWork()
	if work == nil {
		return
	}
	switch {
	case err == nil:
		_, _ = work.Complete(workID, owner, background.StatusCompleted, key+" is booted and ready; take a sim.snapshot() to continue.", "", nil)
	case errors.Is(err, context.DeadlineExceeded) || errors.Is(err, context.Canceled):
		_, _ = work.Complete(workID, owner, background.StatusTimedOut, "", "boot of "+key+" did not finish: "+err.Error(), nil)
	default:
		_, _ = work.Complete(workID, owner, background.StatusFailed, "", "boot of "+key+" failed: "+err.Error(), nil)
	}
}

// promoteBoot registers a still-booting device as background work so the
// session is woken when it settles, and returns at once.
func (r *Runtime) promoteBoot(op *bootOp, key string) (*jskernel.Result, error) {
	m := r.manager
	work := m.backgroundWork()
	m.mu.Lock()
	if op.finished {
		m.mu.Unlock()
		return bootResult(op)
	}
	if work == nil || r.sessionID == "" {
		m.mu.Unlock()
		<-op.done
		return bootResult(op)
	}
	if op.workID == "" {
		w, err := work.Register(background.Options{
			SessionID: r.sessionID,
			Kind:      background.KindSim,
			Metadata:  map[string]string{"device": key},
		})
		if err != nil {
			m.mu.Unlock()
			return nil, fmt.Errorf("could not move the boot to the background: %v", err)
		}
		op.workID, op.owner = w.ID, r.sessionID
		_ = work.SetCancel(w.ID, op.cancel)
	}
	workID := op.workID
	m.mu.Unlock()
	return marshalResult(map[string]any{
		"booted":     false,
		"background": true,
		"work_id":    workID,
		"note":       "still booting after 10s, so it continues in the background; you will be notified when it is ready. End your turn or do other work instead of polling sim.devices().",
	})
}
