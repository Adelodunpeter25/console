package simuse

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"time"

	"github.com/Adelodunpeter25/sim-go/sdk"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
)

var (
	screenLimit = 80
)

// screenshotEdge is the longest side the vision models look at; they scale
// anything larger down themselves.
const screenshotEdge = 1568

// maxDiffLines is how many new or changed elements an action lists on their
// own, beside the whole new screen.
const maxDiffLines = 12

var deviceArgs = map[string]ArgSpec{
	"platform": str(false, "ios or android; inferred from id, or from the only booted device"),
	"id":       str(false, "device id or name from sim.devices(); defaults to the only booted device"),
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
		{name: "devices", description: "Every simulator and emulator with platform, id, name and state (booted, booting, shutdown). Returns {devices: [...]}; the list is the devices property.", args: map[string]ArgSpec{}, handler: (*Runtime).Devices},
		{name: "boot", description: "Boot a device and wait until it is ready (Android can take minutes). Returns immediately when already booted, with the live id and name. Slim by default; pass slim:false for everything enabled.", args: map[string]ArgSpec{
			"platform": str(false, "ios or android; looked up from id when omitted"),
			"id":       str(true, "device id or name from sim.devices().devices"),
			"slim":     boolean(false, "default true; disables ~45 bloat packages incl. Chrome/Play Store (Android) — sim.restore() re-enables them"),
			"env":      {"object", false, "per-boot env overrides for this boot only (Android): SIM_GO_ANDROID_GPU (host, lavapipe, swiftshader_indirect; default host on macOS, lavapipe on Linux when supported), SIM_GO_ANDROID_RAM_MB (default 6144), SIM_GO_ANDROID_COLD (set to force cold boot), SIM_GO_ANDROID_BOOT_TIMEOUT (Go duration), ANDROID_HOME. Values are strings."},
		}, handler: (*Runtime).Boot},
		{name: "restore", description: "Re-enable the packages a slim boot disabled. Call this when launch or open_url fails on a disabled package.", args: withDevice(nil), handler: (*Runtime).Restore},
		{name: "shutdown", description: "Power a device off.", args: withDevice(nil), handler: (*Runtime).Shutdown},
		{name: "snapshot", description: "The accessibility tree as compact text: one line per element with a ref (@e3), role, label and value, interactive elements first. Take one before acting; refs expire after every action.", args: withDevice(map[string]ArgSpec{
			"selector": str(false, "only elements matching e.g. text=Login,role=button (fields: id, text, label, role, ref)"),
		}), handler: (*Runtime).Snapshot},
		{name: "screenshot", description: "The screen as an image. End the script with the result so you see it. Use when the tree is sparse or you need to see layout.", args: withDevice(nil), handler: (*Runtime).Screenshot},
		{name: "tap", description: "Tap an element by ref (best), selector, or normalized point. Returns the new screen unless settle is false.", args: withDevice(map[string]ArgSpec{
			"ref":        str(false, "ref from the latest snapshot, e.g. @e3"),
			"selector":   str(false, "selector such as id=submit; must match exactly one element"),
			"x":          num(false, "normalized 0..1 horizontal point (with y)"),
			"y":          num(false, "normalized 0..1 vertical point (with x)"),
			"settle":     boolean(false, "wait for the screen to stop changing and return it (default true)"),
			"timeout_ms": num(false, "settle timeout, default 5000"),
		}), handler: (*Runtime).Tap},
		{name: "fill", description: "Tap a text field and REPLACE its contents with text (it does not append). With settle the result has fill {status, got}: verified, reformatted, mismatch or unverified (masked/not found). A mismatch is reported, not thrown; check it. Masked values are never returned.", args: withDevice(map[string]ArgSpec{
			"ref":        str(false, "ref of the field"),
			"selector":   str(false, "selector of the field"),
			"text":       str(true, "text to type"),
			"settle":     boolean(false, "wait for the screen to settle and return it (default true)"),
			"timeout_ms": num(false, "settle timeout, default 5000"),
		}), handler: (*Runtime).Fill},
		{name: "press", description: "Press a button: home, back, lock, power, volume-up, volume-down, menu, app-switcher. iOS supports home, lock, power, side, siri.", args: withDevice(map[string]ArgSpec{
			"button":     str(true, "button name"),
			"settle":     boolean(false, "wait for the screen to settle and return it (default true)"),
			"timeout_ms": num(false, "settle timeout, default 5000"),
		}), handler: (*Runtime).Press},
		{name: "swipe", description: "Swipe between two points in device pixels (iOS: points). Use for scrolling when no element can be targeted.", args: withDevice(map[string]ArgSpec{
			"x1": num(true, "start x"), "y1": num(true, "start y"),
			"x2": num(true, "end x"), "y2": num(true, "end y"),
			"duration_ms": num(false, "default 300"),
		}), handler: (*Runtime).Swipe},
		{name: "scroll", description: "Scroll a target (or the whole screen when none is given). direction is the content revealed: down shows what is below. Refs expire.", args: withDevice(map[string]ArgSpec{
			"ref": str(false, "ref from the latest snapshot"), "selector": str(false, "selector matching exactly one element"), "x": num(false, "normalized 0..1 point (with y)"), "y": num(false, "normalized 0..1 point (with x)"),
			"direction": str(true, "up, down, left or right (content revealed)"),
			"amount":    num(false, "fraction of the region, 0..1, default 0.5"),
			"settle":    boolean(false, "wait for the screen to settle and return it (default true)"), "timeout_ms": num(false, "settle timeout, default 5000"),
		}), handler: (*Runtime).Scroll},
		{name: "swipe_to", description: "Swipe a target (or the whole screen) in a finger direction. Refs expire.", args: withDevice(map[string]ArgSpec{
			"ref": str(false, "ref from the latest snapshot"), "selector": str(false, "selector matching exactly one element"), "x": num(false, "normalized 0..1 point (with y)"), "y": num(false, "normalized 0..1 point (with x)"),
			"direction": str(true, "up, down, left or right (finger direction)"),
			"settle":    boolean(false, "wait for the screen to settle and return it (default true)"), "timeout_ms": num(false, "settle timeout, default 5000"),
		}), handler: (*Runtime).SwipeTo},
		{name: "long_press", description: "Press and hold a target.", args: withDevice(map[string]ArgSpec{
			"ref": str(false, "ref from the latest snapshot"), "selector": str(false, "selector matching exactly one element"), "x": num(false, "normalized 0..1 point (with y)"), "y": num(false, "normalized 0..1 point (with x)"),
			"hold_ms": num(false, "hold duration, default 800"),
			"settle":  boolean(false, "wait for the screen to settle and return it (default true)"), "timeout_ms": num(false, "settle timeout, default 5000"),
		}), handler: (*Runtime).LongPress},
		{name: "back", description: "Navigate back (Android back; iOS back gesture).", args: withDevice(map[string]ArgSpec{
			"settle": boolean(false, "wait for the screen to settle and return it (default true)"), "timeout_ms": num(false, "settle timeout, default 5000"),
		}), handler: (*Runtime).Back},
		{name: "scroll_to", description: "Scroll until a selector matches, then return the screen.", args: withDevice(map[string]ArgSpec{
			"selector":    str(true, "selector such as text=Settings"),
			"direction":   str(false, "scroll direction, default down"),
			"max_scrolls": num(false, "default 10"),
		}), handler: (*Runtime).ScrollTo},
		{name: "alert", description: "Read the visible system or app dialog (title and buttons). Throws when there is none. iOS detection is unverified.", args: withDevice(nil), handler: (*Runtime).Alert},
		{name: "handle_alert", description: "Answer the visible dialog.", args: withDevice(map[string]ArgSpec{
			"choice": str(true, "accept, dismiss, or a button label"),
			"settle": boolean(false, "wait for the screen to settle and return it (default true)"), "timeout_ms": num(false, "settle timeout, default 5000"),
		}), handler: (*Runtime).HandleAlert},
		{name: "type", description: "Type text into whatever is focused.", args: withDevice(map[string]ArgSpec{"text": str(true, "text to type")}), handler: (*Runtime).Type},
		{name: "key", description: "Send a key code (Android KEYCODE_* name or number; iOS honors 3, 4, 66, 67).", args: withDevice(map[string]ArgSpec{"code": str(true, "key code")}), handler: (*Runtime).Key},
		{name: "wait", description: "Poll the accessibility tree until a selector matches or the timeout passes. Prefer this to sleeping.", args: withDevice(map[string]ArgSpec{
			"selector":   str(true, "selector such as text=Welcome"),
			"timeout_ms": num(false, "default 5000"),
		}), handler: (*Runtime).Wait},
		{name: "assert", description: "Throw unless a selector matches the current screen.", args: withDevice(map[string]ArgSpec{"selector": str(true, "selector such as text=Welcome")}), handler: (*Runtime).Assert},
		{name: "open_url", description: "Open a URL or deep link on the device. If it fails on a slim-disabled package, call sim.restore() or reboot without slim.", args: withDevice(map[string]ArgSpec{"url": str(true, "URL")}), handler: (*Runtime).OpenURL},
		{name: "apps", description: "Installed apps with running state (iOS only).", args: withDevice(nil), handler: (*Runtime).Apps},
		{name: "launch", description: "Launch an installed app by bundle id (iOS) or package name (Android), optionally with extras. If it fails disabled, call sim.restore() or reboot without slim. Use extras instead of adb am start; use fresh instead of pm clear.", args: withDevice(map[string]ArgSpec{
			"app":    str(true, "bundle id or package"),
			"extras": {"object", false, "launch extras: values are string, boolean or number. Android intent extras; iOS passes them as '-key value' arguments"},
			"fresh":  boolean(false, "DESTRUCTIVE: wipes the app's data (accounts, logins, databases) before launching. Android only (rejected on iOS). Never set unless the user asked for a clean state"),
		}), handler: (*Runtime).Launch},
		{name: "logs", description: "Recent device logs (replaces adb logcat). Defaults to the last 5m and 200 lines; the newest lines are kept, so a small lines value can cut the exception message off the top of a crash trace. Use crashes_only after a crash.", args: withDevice(map[string]ArgSpec{
			"app":          str(false, "package or bundle id to filter on"),
			"since":        str(false, "how far back, a duration like 30s or 10m (default 5m)"),
			"lines":        num(false, "max newest lines to keep (default 200)"),
			"crashes_only": boolean(false, "only crash output"),
		}), handler: (*Runtime).Logs},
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
	switch v := args[name].(type) {
	case float64:
		return v, true
	case int:
		return float64(v), true
	case int32:
		return float64(v), true
	case int64:
		return float64(v), true
	}
	return 0, false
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

// resolve picks the device an action targets: explicit, or the only booted
// one. A recent device list will do unless it has no answer.
func (r *Runtime) resolve(ctx context.Context, args map[string]any) (target, error) {
	svc := r.manager.deviceService()
	if svc == nil {
		return target{}, fmt.Errorf("device simulators are unavailable")
	}
	devs, cached, err := svc.RecentDevices(ctx)
	if err != nil {
		return target{}, err
	}
	platform, id := strArg(args, "platform"), strArg(args, "id")
	t, err := pickDevice(devs, platform, id)
	if err != nil && cached {
		if devs, err = svc.Devices(ctx); err != nil {
			return target{}, err
		}
		t, err = pickDevice(devs, platform, id)
	}
	if err == nil {
		svc.Used(t.id)
	}
	return t, err
}

func pickDevice(devs []sdk.Device, platform, id string) (target, error) {
	if id != "" {
		return resolveByIDOrName(devs, platform, id)
	}
	var booted []sdk.Device
	for _, d := range devs {
		if (platform == "" || d.Platform == platform) && isBootedDevice(d) {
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

func isBootedDevice(d sdk.Device) bool { return d.State == "Booted" || d.State == "device" }

// resolveByIDOrName matches an exact ID first (any state), then an exact Name
// among booted devices, so the AVD name an agent booted by resolves to the
// live serial (emulator-5554). A name shared by several booted devices errors.
func resolveByIDOrName(devs []sdk.Device, platform, id string) (target, error) {
	for _, d := range devs {
		if d.ID == id && (platform == "" || d.Platform == platform) {
			return target{d.Platform, d.ID}, nil
		}
	}
	var named []sdk.Device
	for _, d := range devs {
		if d.Name == id && (platform == "" || d.Platform == platform) && isBootedDevice(d) {
			named = append(named, d)
		}
	}
	switch len(named) {
	case 1:
		return target{named[0].Platform, named[0].ID}, nil
	case 0:
		return target{}, fmt.Errorf("no device %q; call sim.devices() to list them", id)
	}
	ids := make([]string, len(named))
	for i, d := range named {
		ids[i] = d.ID
	}
	return target{}, fmt.Errorf("%d booted devices are named %q (%s); pass one of their ids", len(named), id, strings.Join(ids, ", "))
}

func (r *Runtime) Doctor(ctx context.Context, _ map[string]any) (*jskernel.Result, error) {
	c, err := r.sdkClient()
	if err != nil {
		return nil, err
	}
	return marshalResult(c.Doctor(ctx))
}

func (r *Runtime) Devices(ctx context.Context, _ map[string]any) (*jskernel.Result, error) {
	svc := r.manager.deviceService()
	if svc == nil {
		return nil, fmt.Errorf("device simulators are unavailable")
	}
	devs, err := svc.Devices(ctx)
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

func (r *Runtime) Shutdown(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	unlock := r.manager.lock(t.key())
	defer unlock()
	if err := r.manager.deviceService().Shutdown(ctx, t.platform, t.id); err != nil {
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
	shot := imageutil.Shrink(data, "image/"+format, screenshotEdge)
	parts := []jskernel.Part{{Type: "image", Data: shot.Data, MIMEType: shot.Mime}}
	if shot.Resized {
		parts = append(parts, jskernel.Part{Type: "text", Text: fmt.Sprintf(
			"The screen is %dx%d device pixels; the image is scaled to %dx%d. Points for tap are 0..1 and need no scaling, swipe takes device pixels.",
			shot.FromWidth, shot.FromHeight, shot.Width, shot.Height)})
	}
	return &jskernel.Result{Content: parts, StructuredContent: []byte(`{"device":"` + t.id + `"}`)}, nil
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
		return nil, friendlyErr(err)
	}
	out := map[string]any{"applied": res.Applied, "settled": res.Settled}
	if res.Fill != nil {
		fill := map[string]any{"status": res.Fill.Status}
		if res.Fill.Got != "" {
			fill["got"] = res.Fill.Got
		}
		out["fill"] = fill
	}
	if !res.Settled && res.Observation != nil {
		out["settle_note"] = "the screen was still changing at the timeout; this is the last capture"
	}
	if res.Observation != nil {
		for k, v := range screenText(res.Observation) {
			out[k] = v
		}
	}
	if res.Diff != nil {
		added, changed, removed := len(res.Diff.Added), len(res.Diff.Changed), len(res.Diff.Removed)
		out["changed"] = added + changed + removed
		if res.Observation != nil && added+changed > maxDiffLines {
			// The new screen above already lists them, with the same refs.
			out["diff"] = fmt.Sprintf("not listed: %d added, %d changed, %d removed", added, changed, removed)
			return marshalResult(out)
		}
		diff := map[string]any{}
		if len(res.Diff.Added) > 0 {
			diff["added"] = nodeLines(res.Diff.Added)
		}
		if len(res.Diff.Changed) > 0 {
			diff["changed"] = nodeLines(res.Diff.Changed)
		}
		if len(res.Diff.Removed) > 0 {
			diff["removed"] = res.Diff.Removed
		}
		out["diff"] = diff
	}
	return marshalResult(out)
}

func opts(args map[string]any) sdk.ActionOptions {
	settle := true
	if v, ok := args["settle"].(bool); ok {
		settle = v
	}
	o := sdk.ActionOptions{Settle: settle}
	if v, ok := numArg(args, "timeout_ms"); ok && v > 0 {
		o.Timeout = time.Duration(v) * time.Millisecond
	}
	return o
}

func nodeLines(nodes []sdk.AXNode) []string {
	out := make([]string, 0, len(nodes))
	for _, n := range nodes {
		line := fmt.Sprintf("%s [%s]", n.Ref, n.Role)
		if n.Label != "" {
			line += fmt.Sprintf(" %q", n.Label)
		}
		if n.Value != "" {
			line += fmt.Sprintf(" value=%q", n.Value)
		}
		out = append(out, line)
	}
	return out
}

// friendlyErr adds the next step to the typed sdk errors.
func friendlyErr(err error) error {
	err = trimRepeatedJSError(err)
	hint := ""
	switch {
	case errors.Is(err, sdk.ErrRefExpired), errors.Is(err, sdk.ErrRefGenerationMismatch), errors.Is(err, sdk.ErrRefNotIssued):
		hint = "refs expire after every action; take a fresh sim.snapshot()"
	case errors.Is(err, sdk.ErrTargetNotFound):
		hint = "nothing matches; take a sim.snapshot() or try sim.scroll_to"
	case errors.Is(err, sdk.ErrTargetAmbiguous):
		hint = "several elements match; use a ref or a narrower selector"
	case errors.Is(err, sdk.ErrTargetOffscreen):
		hint = "the element has no usable bounds; scroll it into view or tap by normalized point"
	case errors.Is(err, sdk.ErrAXUnavailable), errors.Is(err, sdk.ErrAXSparse):
		hint = "the tree is unavailable; use sim.screenshot() and normalized-point taps"
	case errors.Is(err, sdk.ErrAlertNotFound):
		hint = "no dialog is on screen"
	}
	if hint == "" {
		return err
	}
	return fmt.Errorf("%w (%s)", err, hint)
}

// trimRepeatedJSError collapses a doubled "JavaScript error:" prefix.
func trimRepeatedJSError(err error) error {
	if err == nil {
		return nil
	}
	msg := err.Error()
	for strings.HasPrefix(msg, "JavaScript error: ") {
		rest := strings.TrimPrefix(msg, "JavaScript error: ")
		if !strings.HasPrefix(rest, "JavaScript error: ") {
			break
		}
		msg = rest
	}
	if msg == err.Error() {
		return err
	}
	return errors.New(msg)
}

// disabledHint names the restore step for a slim-disabled package failure.
// The typed sdk.ErrPackageDisabled is preferred; the string match is only a
// fallback for errors the SDK did not wrap.
func disabledHint(err error, pkg string) string {
	if err == nil {
		return ""
	}
	if errors.Is(err, sdk.ErrPackageDisabled) {
		if pkg != "" {
			return pkg + " is disabled (slim boot); call sim.restore() or reboot without slim"
		}
		return "a package is disabled (slim boot); call sim.restore() or reboot without slim"
	}
	if pkg == "" {
		return ""
	}
	msg := err.Error()
	low := strings.ToLower(msg)
	if strings.Contains(low, "disabled") && strings.Contains(msg, pkg) {
		return fmt.Sprintf("%s is disabled (slim boot); call sim.restore() or reboot without slim", pkg)
	}
	if strings.Contains(low, "monkey") && strings.Contains(low, "no activities found") {
		if strings.Contains(msg, pkg) {
			return fmt.Sprintf("%s has no launchable activity — it may be disabled by a slim boot; call sim.restore() or reboot without slim", pkg)
		}
	}
	if strings.Contains(low, "is disabled") {
		return fmt.Sprintf("%s is disabled (slim boot); call sim.restore() or reboot without slim", pkg)
	}
	return ""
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
		return nil, friendlyErr(err)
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
		return nil, friendlyErr(err)
	}
	if out == nil {
		out = map[string]any{}
	}
	out["ok"] = true
	return marshalResult(out)
}

// disabledAware wraps an Android failure that names a disabled package with
// the restore hint; iOS has no slim-disabled apps and passes through.
func (r *Runtime) disabledAware(platform string, pkg string, err error) error {
	if err == nil {
		return nil
	}
	if platform == "android" {
		if hint := disabledHint(err, pkg); hint != "" {
			return fmt.Errorf("%s: %w", hint, err)
		}
	}
	return friendlyErr(err)
}

func (r *Runtime) OpenURL(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	url, err := requireStr(args, "url")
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
	if err := c.OpenURL(ctx, t.platform, t.id, url); err != nil {
		return nil, r.disabledAware(t.platform, urlPkgHint(url), err)
	}
	return marshalResult(map[string]any{"ok": true})
}

// urlPkgHint best-effort extracts a package from a URL's scheme for the
// disabled-package hint; empty means no package is named.
func urlPkgHint(url string) string {
	if i := strings.Index(url, "://"); i > 0 {
		return url[:i]
	}
	if i := strings.Index(url, ":"); i > 0 {
		return url[:i]
	}
	return ""
}

func (r *Runtime) Launch(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	app, err := requireStr(args, "app")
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
	lo := sdk.LaunchOptions{}
	if v, ok := args["extras"]; ok && v != nil {
		m, ok := v.(map[string]any)
		if !ok {
			return nil, fmt.Errorf("extras must be an object of string, boolean or number values")
		}
		for k, ev := range m {
			switch ev.(type) {
			case string, bool, float64, int, int32, int64:
			default:
				return nil, fmt.Errorf("extras.%s must be a string, boolean or number", k)
			}
		}
		lo.Extras = m
	}
	if v, ok := args["fresh"].(bool); ok {
		lo.Fresh = v
	}
	out, err := c.LaunchWith(ctx, t.platform, t.id, app, lo)
	if err != nil {
		return nil, r.disabledAware(t.platform, app, err)
	}
	return marshalResult(map[string]any{"output": out, "ok": true})
}

func (r *Runtime) Logs(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	lo := sdk.LogOptions{App: strArg(args, "app")}
	if v := strArg(args, "since"); v != "" {
		dur, err := time.ParseDuration(v)
		if err != nil || dur <= 0 {
			return nil, fmt.Errorf("since must be a positive duration like 30s or 10m")
		}
		lo.Since = dur
	}
	if v, ok := numArg(args, "lines"); ok && v > 0 {
		lo.Lines = int(v)
	}
	lo.CrashesOnly, _ = args["crashes_only"].(bool)
	c, err := r.sdkClient()
	if err != nil {
		return nil, err
	}
	unlock := r.manager.lock(t.key())
	defer unlock()
	out, err := c.Logs(ctx, t.platform, t.id, lo)
	if err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"logs": out})
}

func (r *Runtime) Restore(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, err
	}
	unlock := r.manager.lock(t.key())
	defer unlock()
	c, err := r.sdkClient()
	if err != nil {
		return nil, err
	}
	if err := c.Restore(ctx, t.platform, t.id); err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"restored": true, "id": t.id})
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

func parseDirection(args map[string]any, def sdk.Direction) (sdk.Direction, error) {
	v := strings.ToLower(strArg(args, "direction"))
	if v == "" {
		if def == "" {
			return "", fmt.Errorf("direction is required")
		}
		return def, nil
	}
	switch d := sdk.Direction(v); d {
	case sdk.Up, sdk.Down, sdk.Left, sdk.Right:
		return d, nil
	}
	return "", fmt.Errorf("direction must be up, down, left or right")
}

// optionalTarget is the whole screen unless the caller names one.
func optionalTarget(args map[string]any) (sdk.Target, error) {
	_, okx := numArg(args, "x")
	_, oky := numArg(args, "y")
	if strArg(args, "ref") == "" && strArg(args, "selector") == "" && !okx && !oky {
		return sdk.Target{}, nil
	}
	return actionTarget(args)
}

// gestureSession resolves the device, opens its session and takes the device lock.
func (r *Runtime) gestureSession(ctx context.Context, args map[string]any) (*sdk.Session, func(), error) {
	t, err := r.resolve(ctx, args)
	if err != nil {
		return nil, nil, err
	}
	s, err := r.session(ctx, t.platform, t.id)
	if err != nil {
		return nil, nil, err
	}
	return s, r.manager.lock(t.key()), nil
}

func (r *Runtime) Scroll(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	dir, err := parseDirection(args, "")
	if err != nil {
		return nil, err
	}
	tg, err := optionalTarget(args)
	if err != nil {
		return nil, err
	}
	amount := 0.5
	if v, ok := numArg(args, "amount"); ok {
		if v <= 0 || v > 1 {
			return nil, fmt.Errorf("amount must be in (0, 1]")
		}
		amount = v
	}
	s, unlock, err := r.gestureSession(ctx, args)
	if err != nil {
		return nil, err
	}
	defer unlock()
	return actionResult(s.Scroll(ctx, tg, dir, amount, opts(args)))
}

func (r *Runtime) SwipeTo(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	dir, err := parseDirection(args, "")
	if err != nil {
		return nil, err
	}
	tg, err := optionalTarget(args)
	if err != nil {
		return nil, err
	}
	s, unlock, err := r.gestureSession(ctx, args)
	if err != nil {
		return nil, err
	}
	defer unlock()
	return actionResult(s.Swipe(ctx, tg, dir, opts(args)))
}

func (r *Runtime) LongPress(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	tg, err := actionTarget(args)
	if err != nil {
		return nil, err
	}
	hold := 800 * time.Millisecond
	if v, ok := numArg(args, "hold_ms"); ok && v > 0 {
		hold = time.Duration(v) * time.Millisecond
	}
	s, unlock, err := r.gestureSession(ctx, args)
	if err != nil {
		return nil, err
	}
	defer unlock()
	return actionResult(s.LongPress(ctx, tg, hold, opts(args)))
}

func (r *Runtime) Back(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	s, unlock, err := r.gestureSession(ctx, args)
	if err != nil {
		return nil, err
	}
	defer unlock()
	return actionResult(s.Back(ctx, opts(args)))
}

func (r *Runtime) ScrollTo(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	sel, err := requireStr(args, "selector")
	if err != nil {
		return nil, err
	}
	dir, err := parseDirection(args, sdk.Down)
	if err != nil {
		return nil, err
	}
	max := 10
	if v, ok := numArg(args, "max_scrolls"); ok && v > 0 {
		max = int(v)
	}
	s, unlock, err := r.gestureSession(ctx, args)
	if err != nil {
		return nil, err
	}
	defer unlock()
	obs, err := s.ScrollTo(ctx, sel, dir, max)
	if err != nil {
		return nil, friendlyErr(err)
	}
	return marshalResult(screenText(obs))
}

func (r *Runtime) Alert(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	s, unlock, err := r.gestureSession(ctx, args)
	if err != nil {
		return nil, err
	}
	defer unlock()
	info, err := s.Alert(ctx)
	if err != nil {
		return nil, friendlyErr(err)
	}
	return marshalResult(info)
}

func (r *Runtime) HandleAlert(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	choice, err := requireStr(args, "choice")
	if err != nil {
		return nil, err
	}
	s, unlock, err := r.gestureSession(ctx, args)
	if err != nil {
		return nil, err
	}
	defer unlock()
	return actionResult(s.HandleAlert(ctx, choice, opts(args)))
}
