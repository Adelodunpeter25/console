package simuse

import (
	"context"
	"fmt"
	"strings"
	"time"

	"github.com/Adelodunpeter25/sim-go/sdk"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

var (
	bootTimeout = 5 * time.Minute
	screenLimit = 80
)

var deviceArgs = map[string]ArgSpec{
	"platform": str(false, "ios or android; inferred from id, or from the only booted device"),
	"id":       str(false, "device id from sim.devices(); defaults to the only booted device"),
}

func withDevice(extra map[string]ArgSpec) map[string]ArgSpec {
	out := map[string]ArgSpec{}
	for k, v := range deviceArgs {
		out[k] = v
	}
	for k, v := range extra {
		out[k] = v
	}
	return out
}

func simCatalog() []methodDef {
	return []methodDef{
		{name: "help", description: "List sim methods, or search them by query.", args: map[string]ArgSpec{"query": str(false, "words to search names, descriptions and argument docs")}, handler: helpHandler},
		{name: "describe", description: "Full argument docs for one method.", args: map[string]ArgSpec{"name": str(true, "method name, e.g. tap or sim.tap")}, handler: describeHandler},
		{name: "doctor", description: "Which toolchains this machine has (Xcode/simctl, adb, emulator) and free disk space.", args: map[string]ArgSpec{}, handler: (*Runtime).Doctor},
		{name: "devices", description: "Every simulator and emulator with platform, id, name and state (booted, booting, shutdown).", args: map[string]ArgSpec{}, handler: (*Runtime).Devices},
		{name: "boot", description: "Boot a device and wait until it is ready (Android can take minutes). Returns immediately when already booted.", args: map[string]ArgSpec{
			"platform": str(true, "ios or android"),
			"id":       str(true, "device id from sim.devices()"),
		}, handler: (*Runtime).Boot},
		{name: "shutdown", description: "Power a device off.", args: withDevice(nil), handler: (*Runtime).Shutdown},
		{name: "snapshot", description: "The accessibility tree as compact text: one line per element with a ref (@e3), role, label and value, interactive elements first. Take one before acting; refs expire after every action.", args: withDevice(map[string]ArgSpec{
			"selector": str(false, "only elements matching e.g. text=Login,role=button (fields: id, text, label, role, ref)"),
		}), handler: (*Runtime).Snapshot},
		{name: "screenshot", description: "The screen as an image. End the script with the result so you see it. Use when the tree is sparse or you need to see layout.", args: withDevice(nil), handler: (*Runtime).Screenshot},
		{name: "tap", description: "Tap an element by ref (best), selector, or normalized point. Returns the new screen unless settle is false.", args: withDevice(map[string]ArgSpec{
			"ref":      str(false, "ref from the latest snapshot, e.g. @e3"),
			"selector": str(false, "selector such as id=submit; must match exactly one element"),
			"x":        num(false, "normalized 0..1 horizontal point (with y)"),
			"y":        num(false, "normalized 0..1 vertical point (with x)"),
			"settle":   boolean(false, "re-read the screen after the tap (default true)"),
		}), handler: (*Runtime).Tap},
		{name: "fill", description: "Tap a text field then type into it.", args: withDevice(map[string]ArgSpec{
			"ref":      str(false, "ref of the field"),
			"selector": str(false, "selector of the field"),
			"text":     str(true, "text to type"),
			"settle":   boolean(false, "re-read the screen afterwards (default true)"),
		}), handler: (*Runtime).Fill},
		{name: "press", description: "Press a button: home, back, lock, power, volume-up, volume-down, menu, app-switcher. iOS supports home, lock, power, side, siri.", args: withDevice(map[string]ArgSpec{
			"button": str(true, "button name"),
			"settle": boolean(false, "re-read the screen afterwards (default true)"),
		}), handler: (*Runtime).Press},
		{name: "swipe", description: "Swipe between two points in device pixels (iOS: points). Use for scrolling when no element can be targeted.", args: withDevice(map[string]ArgSpec{
			"x1": num(true, "start x"), "y1": num(true, "start y"),
			"x2": num(true, "end x"), "y2": num(true, "end y"),
			"duration_ms": num(false, "default 300"),
		}), handler: (*Runtime).Swipe},
		{name: "type", description: "Type text into whatever is focused.", args: withDevice(map[string]ArgSpec{"text": str(true, "text to type")}), handler: (*Runtime).Type},
		{name: "key", description: "Send a key code (Android KEYCODE_* name or number; iOS honors 3, 4, 66, 67).", args: withDevice(map[string]ArgSpec{"code": str(true, "key code")}), handler: (*Runtime).Key},
		{name: "wait", description: "Poll the accessibility tree until a selector matches or the timeout passes. Prefer this to sleeping.", args: withDevice(map[string]ArgSpec{
			"selector":   str(true, "selector such as text=Welcome"),
			"timeout_ms": num(false, "default 5000"),
		}), handler: (*Runtime).Wait},
		{name: "assert", description: "Throw unless a selector matches the current screen.", args: withDevice(map[string]ArgSpec{"selector": str(true, "selector such as text=Welcome")}), handler: (*Runtime).Assert},
		{name: "open_url", description: "Open a URL or deep link on the device.", args: withDevice(map[string]ArgSpec{"url": str(true, "URL")}), handler: (*Runtime).OpenURL},
		{name: "apps", description: "Installed apps with running state (iOS only).", args: withDevice(nil), handler: (*Runtime).Apps},
		{name: "launch", description: "Launch an installed app by bundle id (iOS) or package name (Android).", args: withDevice(map[string]ArgSpec{"app": str(true, "bundle id or package")}), handler: (*Runtime).Launch},
		{name: "terminate", description: "Stop a running app.", args: withDevice(map[string]ArgSpec{"app": str(true, "bundle id or package")}), handler: (*Runtime).Terminate},
		{name: "install", description: "Install a .apk (Android) or .app directory (iOS).", args: withDevice(map[string]ArgSpec{"path": str(true, "absolute path to the package")}), handler: (*Runtime).Install},
		{name: "uninstall", description: "Remove an installed app.", args: withDevice(map[string]ArgSpec{"app": str(true, "bundle id or package")}), handler: (*Runtime).Uninstall},
		{name: "appearance", description: "Read or set dark/light mode.", args: withDevice(map[string]ArgSpec{"mode": str(false, "dark or light; omit to read")}), handler: (*Runtime).Appearance},
	}
}

type target struct{ platform, id string }

func (t target) key() string { return t.platform + ":" + t.id }

func strArg(args map[string]any, name string) string {
	v, _ := args[name].(string)
	return v
}

func numArg(args map[string]any, name string) (float64, bool) {
	v, ok := args[name].(float64)
	return v, ok
}

func requireStr(args map[string]any, name string) (string, error) {
	v := strArg(args, name)
	if v == "" {
		return "", fmt.Errorf("%s is required", name)
	}
	return v, nil
}

func requireNum(args map[string]any, name string) (int, error) {
	v, ok := numArg(args, name)
	if !ok {
		return 0, fmt.Errorf("%s is required and must be a number", name)
	}
	return int(v), nil
}

func (r *Runtime) sdkClient() (*sdk.Client, error) {
	c := r.manager.client()
	if c == nil {
		return nil, fmt.Errorf("device simulators are unavailable")
	}
	return c, nil
}

// resolve picks the device an action targets: explicit, or the only booted one.
func (r *Runtime) resolve(ctx context.Context, args map[string]any) (target, error) {
	c, err := r.sdkClient()
	if err != nil {
		return target{}, err
	}
	platform, id := strArg(args, "platform"), strArg(args, "id")
	devs, err := c.ListAll(ctx)
	if err != nil {
		return target{}, err
	}
	if id != "" {
		for _, d := range devs {
			if d.ID == id && (platform == "" || d.Platform == platform) {
				return target{d.Platform, d.ID}, nil
			}
		}
		return target{}, fmt.Errorf("no device %q; call sim.devices() to list them", id)
	}
	var booted []sdk.Device
	for _, d := range devs {
		if (platform == "" || d.Platform == platform) && (d.State == "Booted" || d.State == "device") {
			booted = append(booted, d)
		}
	}
	switch len(booted) {
	case 0:
		return target{}, fmt.Errorf("no booted device; call sim.devices() then sim.boot({platform, id})")
	case 1:
		return target{booted[0].Platform, booted[0].ID}, nil
	}
	names := make([]string, len(booted))
	for i, d := range booted {
		names[i] = fmt.Sprintf("%s (%s %s)", d.Name, d.Platform, d.ID)
	}
	return target{}, fmt.Errorf("%d devices are booted; pass id: %s", len(booted), strings.Join(names, ", "))
}

func (r *Runtime) Doctor(ctx context.Context, _ map[string]any) (*jskernel.Result, error) {
	c, err := r.sdkClient()
	if err != nil {
		return nil, err
	}
	return marshalResult(c.Doctor(ctx))
}

func (r *Runtime) Devices(ctx context.Context, _ map[string]any) (*jskernel.Result, error) {
	c, err := r.sdkClient()
	if err != nil {
		return nil, err
	}
	devs, err := c.ListAll(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]map[string]any, 0, len(devs))
	for _, d := range devs {
		state := "shutdown"
		switch d.State {
		case "Booted", "device":
			state = "booted"
		case "Booting", "offline":
			state = "booting"
		}
		out = append(out, map[string]any{"platform": d.Platform, "id": d.ID, "name": d.Name, "state": state, "os": d.OS})
	}
	return marshalResult(map[string]any{"devices": out})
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
	bctx, cancel := context.WithTimeout(ctx, bootTimeout)
	defer cancel()
	if err := c.BootWith(bctx, platform, id, sdk.BootOptions{Slim: true}); err != nil {
		return nil, fmt.Errorf("boot failed: %w", err)
	}
	return marshalResult(map[string]any{"booted": true})
}

func (r *Runtime) Shutdown(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	c, _ := r.sdkClient()
	unlock := r.manager.lock(t.key())
	defer unlock()
	if err := c.Shutdown(ctx, t.platform, t.id); err != nil {
		return nil, err
	}
	r.forget(t.platform, t.id)
	return marshalResult(map[string]any{"shutdown": true})
}

func screenText(obs *sdk.Observation) map[string]any {
	out := map[string]any{"generation": obs.Generation, "quality": string(obs.Quality), "screen": obs.Text(screenLimit)}
	if obs.Warning != "" {
		out["warning"] = obs.Warning
	}
	if obs.Quality != sdk.AXFull {
		out["hint"] = "the tree is not complete; use sim.screenshot() and normalized-point taps if elements are missing"
	}
	return out
}

func (r *Runtime) Snapshot(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	s, err := r.session(ctx, t.platform, t.id)
	if err != nil {
		return nil, err
	}
	unlock := r.manager.lock(t.key())
	defer unlock()
	var obs *sdk.Observation
	if sel := strArg(args, "selector"); sel != "" {
		obs, err = s.Find(ctx, sel)
	} else {
		obs, err = s.Snapshot(ctx)
	}
	if err != nil {
		return nil, err
	}
	return marshalResult(screenText(obs))
}

func (r *Runtime) Screenshot(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	c, _ := r.sdkClient()
	data, format, err := c.ScreenshotBytes(ctx, t.platform, t.id)
	if err != nil {
		return nil, err
	}
	if format == "" {
		format = "png"
	}
	return &jskernel.Result{
		Content:           []jskernel.Part{{Type: "image", Data: data, MIMEType: "image/" + format}},
		StructuredContent: []byte(`{"device":"` + t.id + `"}`),
	}, nil
}

func actionTarget(args map[string]any) (sdk.Target, error) {
	if ref := strArg(args, "ref"); ref != "" {
		return sdk.Ref(ref), nil
	}
	if sel := strArg(args, "selector"); sel != "" {
		return sdk.Select(sel), nil
	}
	x, okx := numArg(args, "x")
	y, oky := numArg(args, "y")
	if okx && oky {
		if x < 0 || x > 1 || y < 0 || y > 1 {
			return sdk.Target{}, fmt.Errorf("x and y are normalized 0..1")
		}
		return sdk.At(x, y), nil
	}
	return sdk.Target{}, fmt.Errorf("give ref, selector, or both x and y")
}

func actionResult(res *sdk.ActionResult, err error) (*jskernel.Result, error) {
	if err != nil {
		if res != nil && res.Applied {
			return nil, fmt.Errorf("%w (the action was already sent; take a fresh snapshot)", err)
		}
		return nil, err
	}
	out := map[string]any{"applied": res.Applied}
	if res.Observation != nil {
		for k, v := range screenText(res.Observation) {
			out[k] = v
		}
	}
	if res.Diff != nil {
		out["changed"] = len(res.Diff.Added) + len(res.Diff.Changed) + len(res.Diff.Removed)
	}
	return marshalResult(out)
}

func opts(args map[string]any) sdk.ActionOptions {
	settle := true
	if v, ok := args["settle"].(bool); ok {
		settle = v
	}
	return sdk.ActionOptions{Settle: settle}
}

func (r *Runtime) Tap(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	tg, err := actionTarget(args)
	if err != nil {
		return nil, err
	}
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	s, err := r.session(ctx, t.platform, t.id)
	if err != nil {
		return nil, err
	}
	unlock := r.manager.lock(t.key())
	defer unlock()
	return actionResult(s.Tap(ctx, tg, opts(args)))
}

func (r *Runtime) Fill(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	text, err := requireStr(args, "text")
	if err != nil {
		return nil, err
	}
	tg, err := actionTarget(args)
	if err != nil {
		return nil, err
	}
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	s, err := r.session(ctx, t.platform, t.id)
	if err != nil {
		return nil, err
	}
	unlock := r.manager.lock(t.key())
	defer unlock()
	return actionResult(s.Fill(ctx, tg, text, opts(args)))
}

func (r *Runtime) Press(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	button, err := requireStr(args, "button")
	if err != nil {
		return nil, err
	}
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	s, err := r.session(ctx, t.platform, t.id)
	if err != nil {
		return nil, err
	}
	unlock := r.manager.lock(t.key())
	defer unlock()
	return actionResult(s.Press(ctx, strings.ReplaceAll(strings.ToLower(button), "_", "-"), opts(args)))
}

// rawAction runs a coordinate-level verb. It expires the session's refs, so
// the next tap must follow a fresh snapshot.
func (r *Runtime) rawAction(ctx context.Context, args map[string]any, fn func(*sdk.Client, target) error) (*jskernel.Result, error) {
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	c, _ := r.sdkClient()
	unlock := r.manager.lock(t.key())
	defer unlock()
	r.forget(t.platform, t.id)
	if err := fn(c, t); err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"applied": true, "note": "refs are expired; take a new sim.snapshot()"})
}

func (r *Runtime) Swipe(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	var p [4]int
	for i, name := range []string{"x1", "y1", "x2", "y2"} {
		v, err := requireNum(args, name)
		if err != nil {
			return nil, err
		}
		p[i] = v
	}
	ms := 300
	if v, ok := numArg(args, "duration_ms"); ok {
		ms = int(v)
	}
	return r.rawAction(ctx, args, func(c *sdk.Client, t target) error {
		return c.Swipe(ctx, t.platform, t.id, p[0], p[1], p[2], p[3], ms)
	})
}

func (r *Runtime) Type(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	text, err := requireStr(args, "text")
	if err != nil {
		return nil, err
	}
	return r.rawAction(ctx, args, func(c *sdk.Client, t target) error { return c.Type(ctx, t.platform, t.id, text) })
}

func (r *Runtime) Key(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	code, err := requireStr(args, "code")
	if err != nil {
		return nil, err
	}
	return r.rawAction(ctx, args, func(c *sdk.Client, t target) error { return c.Key(ctx, t.platform, t.id, code) })
}

func (r *Runtime) Wait(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	sel, err := requireStr(args, "selector")
	if err != nil {
		return nil, err
	}
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	s, err := r.session(ctx, t.platform, t.id)
	if err != nil {
		return nil, err
	}
	timeout := 5 * time.Second
	if v, ok := numArg(args, "timeout_ms"); ok && v > 0 {
		timeout = time.Duration(v) * time.Millisecond
	}
	unlock := r.manager.lock(t.key())
	defer unlock()
	obs, err := s.Wait(ctx, sel, timeout)
	if err != nil {
		return nil, err
	}
	return marshalResult(screenText(obs))
}

func (r *Runtime) Assert(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	sel, err := requireStr(args, "selector")
	if err != nil {
		return nil, err
	}
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	s, err := r.session(ctx, t.platform, t.id)
	if err != nil {
		return nil, err
	}
	unlock := r.manager.lock(t.key())
	defer unlock()
	if err := s.Assert(ctx, sel); err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"matched": true})
}

// appAction covers the one-shot verbs that take a device and a string.
func (r *Runtime) appAction(ctx context.Context, args map[string]any, field string, fn func(*sdk.Client, target, string) (map[string]any, error)) (*jskernel.Result, error) {
	v, err := requireStr(args, field)
	if err != nil {
		return nil, err
	}
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	c, _ := r.sdkClient()
	unlock := r.manager.lock(t.key())
	defer unlock()
	out, err := fn(c, t, v)
	if err != nil {
		return nil, err
	}
	if out == nil {
		out = map[string]any{}
	}
	out["ok"] = true
	return marshalResult(out)
}

func (r *Runtime) OpenURL(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	return r.appAction(ctx, args, "url", func(c *sdk.Client, t target, v string) (map[string]any, error) {
		return nil, c.OpenURL(ctx, t.platform, t.id, v)
	})
}

func (r *Runtime) Launch(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	return r.appAction(ctx, args, "app", func(c *sdk.Client, t target, v string) (map[string]any, error) {
		out, err := c.Launch(ctx, t.platform, t.id, v)
		return map[string]any{"output": out}, err
	})
}

func (r *Runtime) Terminate(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	return r.appAction(ctx, args, "app", func(c *sdk.Client, t target, v string) (map[string]any, error) {
		return nil, c.Terminate(ctx, t.platform, t.id, v)
	})
}

func (r *Runtime) Install(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	return r.appAction(ctx, args, "path", func(c *sdk.Client, t target, v string) (map[string]any, error) {
		return nil, c.Install(ctx, t.platform, t.id, v)
	})
}

func (r *Runtime) Uninstall(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	return r.appAction(ctx, args, "app", func(c *sdk.Client, t target, v string) (map[string]any, error) {
		return nil, c.Uninstall(ctx, t.platform, t.id, v)
	})
}

func (r *Runtime) Apps(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	c, _ := r.sdkClient()
	apps, err := c.ListApps(ctx, t.platform, t.id)
	if err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"apps": apps})
}

func (r *Runtime) Appearance(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	c, _ := r.sdkClient()
	mode := strings.ToLower(strArg(args, "mode"))
	if mode == "" {
		cur, err := c.Appearance(ctx, t.platform, t.id)
		if err != nil {
			return nil, err
		}
		return marshalResult(map[string]any{"mode": cur})
	}
	if mode != "dark" && mode != "light" {
		return nil, fmt.Errorf("mode must be dark or light")
	}
	if err := c.SetAppearance(ctx, t.platform, t.id, mode); err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"mode": mode})
}
