package simuse

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"testing"

	"github.com/Adelodunpeter25/sim-go/sdk"
)

func fakeDevs() []sdk.Device {
	return []sdk.Device{
		{Platform: "android", ID: "emulator-5554", Name: "Pixel_5_API_35", State: "device"},
		{Platform: "android", ID: "Pixel_5_API_35", Name: "Odd", State: "avd"},
		{Platform: "ios", ID: "ios-1", Name: "iPhone 16", State: "Booted"},
	}
}

func TestResolveByIDOrNameIDWins(t *testing.T) {
	got, err := resolveByIDOrName(fakeDevs(), "", "Pixel_5_API_35")
	if err != nil {
		t.Fatal(err)
	}
	if got.id != "Pixel_5_API_35" || got.platform != "android" {
		t.Fatalf("got %+v, want the exact-ID device", got)
	}
}

func TestResolveByIDOrNameNameMatchesBooted(t *testing.T) {
	got, err := resolveByIDOrName(fakeDevs(), "android", "Pixel_5_API_35")
	if err != nil {
		t.Fatal(err)
	}
	// Platform-filtered here the exact ID still wins; drop it to test the name path.
	_ = got
	devs := []sdk.Device{{Platform: "android", ID: "emulator-5554", Name: "Pixel_5_API_35", State: "device"}}
	got, err = resolveByIDOrName(devs, "", "Pixel_5_API_35")
	if err != nil {
		t.Fatal(err)
	}
	if got.id != "emulator-5554" {
		t.Fatalf("got %+v, want emulator-5554", got)
	}
}

func TestResolveByIDOrNameAmbiguous(t *testing.T) {
	devs := []sdk.Device{
		{Platform: "android", ID: "emulator-5554", Name: "Pixel", State: "device"},
		{Platform: "android", ID: "emulator-5556", Name: "Pixel", State: "device"},
	}
	_, err := resolveByIDOrName(devs, "", "Pixel")
	if err == nil || !strings.Contains(err.Error(), "emulator-5554") || !strings.Contains(err.Error(), "emulator-5556") {
		t.Fatalf("want error listing both ids, got %v", err)
	}
}

func TestResolveByIDOrNameUnknown(t *testing.T) {
	_, err := resolveByIDOrName(fakeDevs(), "", "nope")
	if err == nil || err.Error() != `no device "nope"; call sim.devices() to list them` {
		t.Fatalf("got %v", err)
	}
}

func TestResolveViaRuntimeListFn(t *testing.T) {
	r := &Runtime{listFn: func(context.Context) ([]sdk.Device, error) { return fakeDevs(), nil }}
	got, err := r.resolve(context.Background(), map[string]any{"id": "iPhone 16"})
	if err != nil {
		t.Fatal(err)
	}
	if got.id != "ios-1" {
		t.Fatalf("got %+v", got)
	}
	// No id: two booted devices is ambiguous with platform unfiltered... iOS+Android both booted.
	if _, err := r.resolve(context.Background(), map[string]any{}); err == nil {
		t.Fatal("want ambiguity error with two booted devices")
	}
	got, err = r.resolve(context.Background(), map[string]any{"platform": "ios"})
	if err != nil || got.id != "ios-1" {
		t.Fatalf("sole booted per platform: %+v %v", got, err)
	}
}

func TestBootPayload(t *testing.T) {
	res, err := marshalResult(bootPayload("android", "emulator-5554", "Pixel_5_API_35", true, false))
	if err != nil {
		t.Fatal(err)
	}
	var out map[string]any
	if err := json.Unmarshal(res.StructuredContent, &out); err != nil {
		t.Fatal(err)
	}
	if out["booted"] != true || out["id"] != "emulator-5554" || out["name"] != "Pixel_5_API_35" || out["platform"] != "android" || out["slim"] != true {
		t.Fatalf("payload %v", out)
	}
	op := &bootOp{err: errors.New("boom"), platform: "android", reqID: "Pixel_5_API_35", slim: true}
	if _, err := bootResult(op); err == nil || !strings.Contains(err.Error(), "boom") {
		t.Fatalf("want wrapped boot error, got %v", err)
	}
	op2 := &bootOp{platform: "android", reqID: "Pixel_5_API_35", serial: "emulator-5554", name: "Pixel_5_API_35", slim: false}
	res, err = bootResult(op2)
	if err != nil {
		t.Fatal(err)
	}
	out = nil
	if err := json.Unmarshal(res.StructuredContent, &out); err != nil {
		t.Fatal(err)
	}
	if out["id"] != "emulator-5554" || out["name"] != "Pixel_5_API_35" || out["slim"] != false {
		t.Fatalf("bootResult payload %v", out)
	}
}

func TestRestoreHandler(t *testing.T) {
	var gotPlatform, gotID string
	r := &Runtime{
		manager:   NewManager(),
		listFn:    func(context.Context) ([]sdk.Device, error) { return fakeDevs(), nil },
		restoreFn: func(_ context.Context, platform, id string) error { gotPlatform, gotID = platform, id; return nil },
	}
	res, err := r.Restore(context.Background(), map[string]any{"id": "Pixel_5_API_35", "platform": "android"})
	if err != nil {
		t.Fatal(err)
	}
	if gotPlatform != "android" || gotID != "Pixel_5_API_35" {
		t.Fatalf("restore called with %s/%s", gotPlatform, gotID)
	}
	var out map[string]any
	if err := json.Unmarshal(res.StructuredContent, &out); err != nil {
		t.Fatal(err)
	}
	if out["restored"] != true || out["id"] != "Pixel_5_API_35" {
		t.Fatalf("payload %v", out)
	}
	if _, ok := findMethod("restore"); !ok {
		t.Fatal("restore missing from catalog")
	}
}

func TestFriendlyErrDisabledHint(t *testing.T) {
	err := errors.New("adb shell monkey -p com.android.chrome: Error: Package com.android.chrome is disabled")
	hint := disabledHint(err, "com.android.chrome")
	if hint == "" || !strings.Contains(hint, "com.android.chrome") || !strings.Contains(hint, "sim.restore()") {
		t.Fatalf("hint %q", hint)
	}
	r := &Runtime{manager: NewManager()}
	wrapped := r.disabledAware("android", "com.android.chrome", err)
	if !strings.Contains(wrapped.Error(), "sim.restore()") || !strings.Contains(wrapped.Error(), "is disabled") {
		t.Fatalf("wrapped %v", wrapped)
	}
	// iOS never gets the restore hint.
	if got := r.disabledAware("ios", "com.android.chrome", err).Error(); strings.Contains(got, "sim.restore()") {
		t.Fatalf("iOS should not hint restore: %v", got)
	}
	// Unrelated errors pass through.
	if got := disabledHint(errors.New("device offline"), "com.android.chrome"); got != "" {
		t.Fatalf("unexpected hint %q", got)
	}
	// Typed SDK error is preferred even without a package name in the text.
	typed := fmt.Errorf("%w: %s (slim-disabled; call Restore)", sdk.ErrPackageDisabled, "com.android.chrome")
	if hint := disabledHint(typed, "com.android.chrome"); !strings.Contains(hint, "sim.restore()") {
		t.Fatalf("typed hint %q", hint)
	}
	if hint := disabledHint(typed, ""); hint == "" || !strings.Contains(hint, "sim.restore()") {
		t.Fatalf("typed unnamed hint %q", hint)
	}
	if wrapped := r.disabledAware("android", "com.android.chrome", typed); !errors.Is(wrapped, sdk.ErrPackageDisabled) {
		t.Fatalf("wrapped typed error should still match ErrPackageDisabled: %v", wrapped)
	}
}

func TestFriendlyErrTrimsRepeatedJSError(t *testing.T) {
	err := friendlyErr(errors.New("JavaScript error: JavaScript error: boom"))
	if err.Error() != "JavaScript error: boom" {
		t.Fatalf("got %q", err.Error())
	}
}

func TestActionResultReportsFill(t *testing.T) {
	res, err := actionResult(&sdk.ActionResult{Applied: true, Fill: &sdk.FillCheck{Status: sdk.FillMismatch, Got: "abc"}}, nil)
	if err != nil {
		t.Fatal(err)
	}
	var out map[string]any
	if err := json.Unmarshal(res.StructuredContent, &out); err != nil {
		t.Fatal(err)
	}
	fill, _ := out["fill"].(map[string]any)
	if fill["status"] != "mismatch" || fill["got"] != "abc" {
		t.Fatalf("fill %v", out)
	}
}

func TestLaunchAndLogsAreCatalogued(t *testing.T) {
	for _, name := range []string{"logs", "launch"} {
		if _, ok := findMethod(name); !ok {
			t.Fatalf("missing %s", name)
		}
	}
	def, _ := findMethod("launch")
	if !strings.Contains(def.args["fresh"].Doc, "DESTRUCTIVE") {
		t.Fatal("fresh must be documented as destructive")
	}
}
