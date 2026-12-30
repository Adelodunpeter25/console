package simuse

import (
	"context"
	"errors"
	"fmt"
	"sort"
	"strings"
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
	platform string
	reqID    string
	slim     bool
	env      map[string]string
	serial   string
	name     string
}

// platformOf finds the platform of the one device whose id or name is id.
func (r *Runtime) platformOf(ctx context.Context, id string) string {
	svc := r.manager.deviceService()
	if svc == nil {
		return ""
	}
	devs, err := svc.Devices(ctx)
	if err != nil {
		return ""
	}
	found := ""
	for _, d := range devs {
		if d.ID == id || d.Name == id {
			if found != "" && found != d.Platform {
				return ""
			}
			found = d.Platform
		}
	}
	return found
}

func (r *Runtime) Boot(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	id := strArg(args, "id")
	if id == "" {
		id = strArg(args, "name")
	}
	if id == "" {
		return nil, fmt.Errorf("id is required: a device id or name from sim.devices().devices")
	}
	platform := strArg(args, "platform")
	if platform == "" {
		platform = r.platformOf(ctx, id)
	}
	if platform == "" {
		return nil, fmt.Errorf("platform is required (ios or android); no device named %q was found in sim.devices()", id)
	}
	slim := true
	if v, ok := args["slim"].(bool); ok {
		slim = v
	}
	env, err := bootEnv(args)
	if err != nil {
		return nil, err
	}
	c, err := r.sdkClient()
	if err != nil {
		return nil, err
	}
	if booted, err := c.IsBooted(ctx, platform, id); err == nil && booted {
		serial, name := liveDevice(c, platform, id)
		return marshalResult(bootPayload(platform, serial, name, slim, true))
	}
	m := r.manager
	svc := m.deviceService()
	key := platform + ":" + id
	m.mu.Lock()
	op, joined := m.booting[key]
	if !joined {
		bctx, cancel := context.WithTimeout(context.Background(), bootTimeout)
		op = &bootOp{done: make(chan struct{}), cancel: cancel, label: key, platform: platform, reqID: id, slim: slim, env: env}
		m.booting[key] = op
		go func() {
			defer crashreport.Recover()
			defer cancel()
			err := svc.BootAndWait(bctx, platform, id, slim, env)
			if err == nil || isSlimFailed(err) {
				op.serial, op.name = liveDevice(c, platform, id)
			}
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
	return r.promoteBoot(ctx, op, key)
}

// bootEnvKeys is the allowlist for sim.boot's env override: the Android
// boot variables sim-go reads from the process environment. Binary-path
// overrides (SIM_GO_IDB_COMPANION, SIM_GO_SCRCPY_SERVER) and
// SIM_GO_LIVE_ANDROID_ID are deliberately excluded — they are server
// setup, not per-boot choices.
var bootEnvKeys = []string{
	"SIM_GO_ANDROID_GPU",
	"SIM_GO_ANDROID_RAM_MB",
	"SIM_GO_ANDROID_COLD",
	"SIM_GO_ANDROID_BOOT_TIMEOUT",
	"ANDROID_HOME",
}

// bootEnv validates args["env"] against bootEnvKeys. Values must be
// strings; everything else is ignored (err nil, env nil).
func bootEnv(args map[string]any) (map[string]string, error) {
	raw, ok := args["env"]
	if !ok || raw == nil {
		return nil, nil
	}
	m, ok := raw.(map[string]any)
	if !ok {
		return nil, fmt.Errorf("env must be an object of string values, e.g. {SIM_GO_ANDROID_GPU: \"host\"}")
	}
	allowed := map[string]bool{}
	for _, k := range bootEnvKeys {
		allowed[k] = true
	}
	keys := make([]string, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var bad []string
	out := map[string]string{}
	for _, k := range keys {
		if !allowed[k] {
			bad = append(bad, k)
			continue
		}
		v, ok := m[k].(string)
		if !ok {
			return nil, fmt.Errorf("env.%s must be a string", k)
		}
		out[k] = v
	}
	if len(bad) > 0 {
		return nil, fmt.Errorf("env keys not allowed on boot: %s (allowed: %s)", strings.Join(bad, ", "), strings.Join(bootEnvKeys, ", "))
	}
	return out, nil
}

// liveDevice finds the booted device for a boot request (by ID or name) and
// returns its live serial and name. Best-effort: empty strings on any failure.
func liveDevice(c *sdk.Client, platform, id string) (string, string) {
	devs, err := c.ListAll(context.Background())
	if err != nil {
		return "", ""
	}
	for _, d := range devs {
		if d.Platform == platform && (d.ID == id || d.Name == id) && isBootedDevice(d) {
			return d.ID, d.Name
		}
	}
	return "", ""
}

// bootPayload is the success shape every boot path returns, so the agent
// learns the live serial without a devices() call.
func bootPayload(platform, serial, name string, slim bool, already bool) map[string]any {
	out := map[string]any{"booted": true, "id": serial, "platform": platform, "slim": slim}
	if serial == "" && name != "" {
		out["id"] = name
	}
	if name != "" {
		out["name"] = name
	}
	if already {
		out["note"] = "already booted"
	}
	return out
}

// isSlimFailed reports a boot whose device came up but whose slim step
// failed: the SDK wraps that as "booted, but slim failed: ..." and leaves
// the device running (an unreachable device now errors where slim used to
// return success). The boot still counts, with slim reported as not applied.
func isSlimFailed(err error) bool {
	return err != nil && strings.Contains(err.Error(), "booted, but slim failed")
}

func bootResult(op *bootOp) (*jskernel.Result, error) {
	if op.err != nil && !isSlimFailed(op.err) {
		return nil, fmt.Errorf("boot failed: %w", op.err)
	}
	if op.serial == "" && op.reqID != "" {
		op.serial, op.name = op.reqID, op.reqID
	}
	return marshalResult(bootPayload(op.platform, op.serial, op.name, op.slim && !isSlimFailed(op.err), false))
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
	case err == nil || isSlimFailed(err):
		serial, name := op.serial, op.name
		if serial == "" {
			serial = op.reqID
		}
		msg := key + " is booted and ready"
		if serial != "" {
			msg += " (id: " + serial
			if name != "" {
				msg += ", name: " + name
			}
			msg += fmt.Sprintf(", platform: %s, slim: %t)", op.platform, op.slim && !isSlimFailed(err))
		}
		if isSlimFailed(err) {
			msg += " (slim failed; the device is running unslimmed)"
		}
		msg += "; take a sim.snapshot() to continue."
		_, _ = work.Complete(workID, owner, background.StatusCompleted, msg, "", nil)
	case errors.Is(err, context.DeadlineExceeded) || errors.Is(err, context.Canceled):
		_, _ = work.Complete(workID, owner, background.StatusTimedOut, "", "boot of "+key+" did not finish: "+err.Error(), nil)
	default:
		_, _ = work.Complete(workID, owner, background.StatusFailed, "", "boot of "+key+" failed: "+err.Error(), nil)
	}
}

// promoteBoot registers a still-booting device as background work so the
// session is woken when it settles, and returns at once. Without a session here
// to wake it waits instead.
func (r *Runtime) promoteBoot(ctx context.Context, op *bootOp, key string) (*jskernel.Result, error) {
	m := r.manager
	work := m.backgroundWork()
	m.mu.Lock()
	if op.finished {
		m.mu.Unlock()
		return bootResult(op)
	}
	if work == nil || r.sessionID == "" {
		m.mu.Unlock()
		select {
		case <-op.done:
			return bootResult(op)
		case <-ctx.Done():
			return nil, ctx.Err()
		}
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
