package simuse

import (
	"context"
	"errors"
	"sync"
	"time"

	"github.com/Adelodunpeter25/sim-go/sdk"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

type Runtime struct {
	kernel    *jskernel.Runtime
	manager   *Manager
	sessionID string
	mu        sync.Mutex
	sessions  map[string]*sdk.Session
}

func NewRuntime(m *Manager, sessionID string) (*Runtime, error) {
	r := &Runtime{manager: m, sessionID: sessionID, sessions: map[string]*sdk.Session{}}
	kernel, err := jskernel.New(jskernel.Options{
		Root:             "sim",
		PlainResults:     true,
		InterruptMessage: "sim stopped (timed out or cancelled); an action already sent to the device may have taken effect. Take a fresh sim.snapshot() before retrying.",
	}, kernelMethods(r))
	if err != nil {
		return nil, err
	}
	if err := kernel.RunInitScript("globalThis.help = (a) => sim.help(a || {}); globalThis.describe = (a) => sim.describe(typeof a === 'string' ? {name: a} : a);"); err != nil {
		return nil, err
	}
	r.kernel = kernel
	return r, nil
}

func (r *Runtime) Eval(ctx context.Context, code string, timeout time.Duration) (any, error) {
	out, err := r.kernel.Eval(ctx, code, timeout)
	if err != nil {
		var kernelErr *jskernel.Error
		if errors.As(err, &kernelErr) {
			return nil, tools.NewToolError("%s", kernelErr.Report())
		}
		return nil, err
	}
	return out, nil
}

// session returns the ref-tracking sdk session for a device, creating it on
// first use. Refs live in the sdk session, so it must persist between calls.
func (r *Runtime) session(ctx context.Context, platform, id string) (*sdk.Session, error) {
	key := platform + ":" + id
	r.mu.Lock()
	defer r.mu.Unlock()
	if s, ok := r.sessions[key]; ok {
		return s, nil
	}
	client := r.manager.client()
	if client == nil {
		return nil, errors.New("device simulators are unavailable")
	}
	s, err := client.Session(ctx, platform, id)
	if err != nil {
		return nil, err
	}
	r.sessions[key] = s
	return s, nil
}

func (r *Runtime) forget(platform, id string) {
	r.mu.Lock()
	delete(r.sessions, platform+":"+id)
	r.mu.Unlock()
}
