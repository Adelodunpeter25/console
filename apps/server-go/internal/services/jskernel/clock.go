package jskernel

import (
	"context"
	"errors"
	"sync"
	"time"
)

// evalClock is an evaluation's time budget. It can be paused, so that waiting
// for a person does not use up the time a script has to work.
type evalClock struct {
	context.Context
	cancel context.CancelCauseFunc

	mu       sync.Mutex
	timer    *time.Timer
	deadline time.Time
	left     time.Duration
	pauses   int
}

type evalClockKey struct{}

func newEvalClock(parent context.Context, budget time.Duration) *evalClock {
	ctx, cancel := context.WithCancelCause(parent)
	c := &evalClock{Context: ctx, cancel: cancel, deadline: time.Now().Add(budget)}
	c.timer = time.AfterFunc(budget, func() { cancel(context.DeadlineExceeded) })
	return c
}

// Deadline reports the end of the budget as it stands now. Some tools apply a
// short default timeout of their own when a context has no deadline.
func (c *evalClock) Deadline() (time.Time, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	deadline := c.deadline
	if c.pauses > 0 {
		deadline = time.Now().Add(c.left)
	}
	if outer, ok := c.Context.Deadline(); ok && outer.Before(deadline) {
		deadline = outer
	}
	return deadline, true
}

// Err reports an expired budget the way context.WithTimeout does.
func (c *evalClock) Err() error {
	err := c.Context.Err()
	if err != nil && errors.Is(context.Cause(c.Context), context.DeadlineExceeded) {
		return context.DeadlineExceeded
	}
	return err
}

func (c *evalClock) Value(key any) any {
	if key == (evalClockKey{}) {
		return c
	}
	return c.Context.Value(key)
}

func (c *evalClock) stop() {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.timer.Stop()
	c.cancel(context.Canceled)
}

func (c *evalClock) pause() {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.pauses++
	if c.pauses == 1 {
		c.timer.Stop()
		c.left = max(time.Until(c.deadline), 0)
	}
}

func (c *evalClock) resume() {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.pauses--
	if c.pauses == 0 && c.Context.Err() == nil {
		c.deadline = time.Now().Add(c.left)
		c.timer.Reset(c.left)
	}
}

// PauseTimeout stops the time budget of the evaluation running under ctx, and of
// those it runs in, until the returned function is called. Without an evaluation
// it does nothing.
func PauseTimeout(ctx context.Context) (resume func()) {
	var clocks []*evalClock
	for c, ok := ctx.Value(evalClockKey{}).(*evalClock); ok; c, ok = c.Context.Value(evalClockKey{}).(*evalClock) {
		c.pause()
		clocks = append(clocks, c)
	}
	return sync.OnceFunc(func() {
		for _, c := range clocks {
			c.resume()
		}
	})
}
