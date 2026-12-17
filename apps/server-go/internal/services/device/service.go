// Device simulator service: iOS simulators + Android emulators via the
// sim-go SDK. Owns state mapping, action dispatch, and the live stream pump.
// The pump is transport-agnostic (StreamConn); routes adapt fasthttp's
// websocket to it.
package device

import (
	"context"
	"errors"
	"fmt"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/sim-go/sdk"
	"google.golang.org/protobuf/encoding/protojson"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

var (
	ErrInvalidPlatform = sdk.ErrInvalidPlatform
	ErrNotFound        = sdk.ErrDeviceNotFound
	ErrUnsupported     = errors.New("action not supported")
	ErrBadRequest      = errors.New("bad request")
)

const (
	deviceBootTimeout   = 5 * time.Minute
	DeviceStreamPongTTL = 60 * time.Second
	deviceStreamPing    = DeviceStreamPongTTL * 9 / 10
	// Max wait for the read goroutine to acknowledge a forced close before
	// the upgrade handler returns (it is normally st.WriteClose-fast: the
	// unblocked read errors out in milliseconds).
	deviceReaderWait = 5 * time.Second
)

type Service struct {
	client *sdk.Client
}

func NewService() *Service {
	return &Service{client: sdk.New()}
}

// Client exposes the shared SDK client so the agent's sim kernel drives the
// same devices and pooled helpers as the live view.
func (s *Service) Client() *sdk.Client { return s.client }

// Close tears down pooled helpers (idb companions, stream sessions).
func (s *Service) Close() error { return s.client.Close() }

func deviceState(d sdk.Device) string {
	switch d.State {
	case "Booted", "device":
		return "booted"
	case "Booting", "offline":
		return "booting"
	}
	return "shutdown"
}

func toDescriptor(d sdk.Device) *consolev1.DeviceDescriptor {
	out := &consolev1.DeviceDescriptor{Id: d.ID, Name: d.Name, Platform: d.Platform, State: deviceState(d), IsAvailable: true}
	if d.OS != "" && d.OS != "?" {
		out.OsVersion = &d.OS
	}
	return out
}

func (s *Service) List(ctx context.Context) ([]*consolev1.DeviceDescriptor, error) {
	devs, err := s.client.ListAll(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]*consolev1.DeviceDescriptor, 0, len(devs))
	for _, d := range devs {
		out = append(out, toDescriptor(d))
	}
	return out, nil
}

func (s *Service) Diagnostics(ctx context.Context) *consolev1.DeviceDiagnostics {
	d := s.client.Doctor(ctx)
	out := &consolev1.DeviceDiagnostics{
		XcodeInstalled:     d.XcodeInstalled,
		SimctlAvailable:    d.SimctlAvailable,
		AndroidSdkFound:    d.ADBAvailable || d.EmulatorAvail,
		AdbAvailable:       d.ADBAvailable,
		EmulatorAvailable:  d.EmulatorAvail,
		DiskFreeBytes:      d.DiskFreeBytes,
		HasEnoughDiskSpace: d.HasEnoughDiskGB,
		Errors:             []string{},
	}
	// Detail is a summary even when healthy; only surface real gaps.
	if !d.XcodeInstalled || !d.SimctlAvailable {
		out.Errors = append(out.Errors, "Xcode / simctl not available: iOS simulators disabled")
	}
	if !d.ADBAvailable {
		out.Errors = append(out.Errors, "adb not found: Android devices disabled")
	} else if !d.EmulatorAvail {
		out.Errors = append(out.Errors, "Android emulator not found: AVDs cannot be booted")
	}
	if !d.HasEnoughDiskGB {
		out.Errors = append(out.Errors, "Less than 10 GB of free disk space")
	}
	return out
}

// defaultAndroidRAMMB is the emulator RAM console requests unless the
// operator overrides it via SIM_GO_ANDROID_RAM_MB (read live by sim-go at
// boot; its own fallback is 4096).
const defaultAndroidRAMMB = "6144"

// Boot validates the platform, then boots in the background: Android waits
// for boot_completed (minutes), so callers poll List instead of blocking.
// Devices are slimmed as part of boot to keep the simulator lightweight.
func (s *Service) Boot(platform, id string) error {
	if _, err := s.client.Driver(platform); err != nil {
		return fmt.Errorf("%w: %v", ErrInvalidPlatform, err)
	}
	if platform == "android" {
		if _, ok := os.LookupEnv("SIM_GO_ANDROID_RAM_MB"); !ok {
			os.Setenv("SIM_GO_ANDROID_RAM_MB", defaultAndroidRAMMB)
		}
	}
	go func() {
		defer crashreport.Recover()
		ctx, cancel := context.WithTimeout(context.Background(), deviceBootTimeout)
		defer cancel()
		if err := s.client.BootWith(ctx, platform, id, sdk.BootOptions{Slim: true}); err != nil {
			slog.Warn("device boot failed", "platform", platform, "id", id, "error", err)
		}
	}()
	return nil
}

func (s *Service) Shutdown(ctx context.Context, platform, id string) error {
	return s.client.Shutdown(ctx, platform, id)
}

// ShutdownAll powers off every booted device on every platform.
func (s *Service) ShutdownAll(ctx context.Context) error {
	devs, err := s.client.ListAll(ctx)
	if err != nil {
		return err
	}
	var errs []error
	for _, d := range devs {
		if deviceState(d) != "booted" {
			continue
		}
		if err := s.client.Shutdown(ctx, d.Platform, d.ID); err != nil {
			errs = append(errs, fmt.Errorf("%s: %w", d.Name, err))
		}
	}
	return errors.Join(errs...)
}

// OpenApp installs a package path (.apk/.app) or launches a bundle/package id.
func (s *Service) OpenApp(ctx context.Context, platform, id, app string) (string, error) {
	if app == "" {
		return "", fmt.Errorf("%w: app is required", ErrBadRequest)
	}
	if strings.HasSuffix(app, ".apk") || strings.HasSuffix(app, ".app") {
		return "", s.client.Install(ctx, platform, id, app)
	}
	return s.client.Launch(ctx, platform, id, app)
}

func pixel(v *float64) int {
	if v == nil {
		return 0
	}
	return int(*v)
}

// Interact dispatches a one-shot REST action. Unknown actions are treated
// as hardware buttons (home, back, power, volume_up, ...).
func (s *Service) Interact(ctx context.Context, platform, id string, a *consolev1.DeviceActionRequest) error {
	switch a.Action {
	case "tap":
		return s.client.Tap(ctx, platform, id, pixel(a.X), pixel(a.Y))
	case "swipe":
		ms := 300
		if a.DurationMs != nil {
			ms = int(a.GetDurationMs())
		}
		return s.client.Swipe(ctx, platform, id, pixel(a.X), pixel(a.Y), pixel(a.EndX), pixel(a.EndY), ms)
	case "text", "type":
		return s.client.Type(ctx, platform, id, a.GetText())
	case "key":
		return s.client.Key(ctx, platform, id, a.GetKey())
	case "appearance":
		mode := strings.ToLower(a.GetAppearance())
		if mode == "" || mode == "toggle" {
			// Flip the device's real mode; schedule-based Android values
			// (auto, custom_*) count as light so the toggle goes dark.
			cur, err := s.client.Appearance(ctx, platform, id)
			if err != nil {
				return err
			}
			mode = "dark"
			if cur == "dark" {
				mode = "light"
			}
		}
		if mode != "dark" && mode != "light" {
			return fmt.Errorf("%w: appearance must be dark or light", ErrBadRequest)
		}
		return s.client.SetAppearance(ctx, platform, id, mode)
	case "":
		return fmt.Errorf("%w: action is required", ErrBadRequest)
	}
	return s.client.Press(ctx, platform, id, strings.ReplaceAll(a.Action, "_", "-"))
}

// Screenshot returns the current screen as PNG bytes.
func (s *Service) Screenshot(ctx context.Context, platform, id string) ([]byte, error) {
	dir, err := os.MkdirTemp("", "console-shot-*")
	if err != nil {
		return nil, err
	}
	defer os.RemoveAll(dir)
	out := filepath.Join(dir, "screen.png")
	if err := s.client.Screenshot(ctx, platform, id, out); err != nil {
		return nil, err
	}
	return os.ReadFile(out)
}

// OpenStream attaches a viewer to a booted device. Call before the
// websocket upgrade so failures can still be plain HTTP errors.
//
// quality only applies when this viewer starts the device session; later
// viewers join the running one as-is.
func (s *Service) OpenStream(ctx context.Context, platform, id string, quality sdk.StreamQuality) (*sdk.Stream, error) {
	return s.client.StreamWith(ctx, platform, id, quality)
}

// StreamConn is the slice of a websocket the pump needs. Writes happen
// only from PumpStream's goroutine; ReadText is called from another.
type StreamConn interface {
	WriteText(data []byte) error
	// WriteFrame sends tag followed by data as one binary message without
	// copying data: it is shared between viewers.
	WriteFrame(tag byte, data []byte) error
	WritePing() error
	WriteClose() error
	// CloseConn tears the underlying websocket down (unblocking a blocked
	// ReadText) without implying any wire close status.
	CloseConn()
	// ReadText blocks for the next text frame; non-text frames are skipped
	// by the adapter. Any error ends the stream.
	ReadText() ([]byte, error)
}

// PumpStream serves one viewer until either side ends. Wire:
//
//	server -> viewer  text    DeviceStreamMeta
//	server -> viewer  binary  [tag] payload (description | key | delta)
//	viewer -> server  text    sdk.Input JSON
//
// plus a ping every ~54s. Closes st.
//
// Lifecycle discipline (this used to crash the whole server): the reader
// below runs on the hijacked fasthttp connection, which is released the
// moment the upgrade handler returns. So on every exit path the handler
// first closes the underlying websocket (unblocking the reader), then waits
// for the reader to acknowledge before returning. The reader additionally
// recovers hard from its own panics as defense in depth: a goroutine panic
// would take the whole daemon down.
func PumpStream(conn StreamConn, st *sdk.Stream) {
	device := st.Meta().Name
	stats := newStreamStats(device)
	defer func() { stats.flush(true) }()
	var once sync.Once
	detach := func() { once.Do(func() { _ = st.Close() }) }
	defer detach()

	readerDone := make(chan struct{})
	go func() {
		defer crashreport.Recover()
		defer close(readerDone)
		defer func() {
			if r := recover(); r != nil {
				slog.Error("device stream reader panic", "panic", r)
			}
		}()
		defer detach() // ends Packets, which ends the writer
		for {
			data, err := conn.ReadText()
			if err != nil {
				return
			}
			if logClientStats(device, data) {
				continue
			}
			var in sdk.Input
			if json.Unmarshal(data, &in) != nil {
				continue
			}
			// Synchronous keeps touch down/move/up ordered; a rejected
			// input never ends the session.
			_ = st.Input(in)
		}
	}()

	ping := time.NewTicker(deviceStreamPing)
	defer ping.Stop()
	statsTick := time.NewTicker(deviceStatsEvery)
	defer statsTick.Stop()
loop:
	for {
		select {
		case p, ok := <-st.Packets():
			if !ok {
				_ = conn.WriteClose()
				break loop
			}
			queued := len(st.Packets())
			began := time.Now()
			if err := writePacket(conn, p); err != nil {
				break loop
			}
			if p.Kind == sdk.PacketKeyFrame || p.Kind == sdk.PacketDelta {
				var age time.Duration
				if !p.At.IsZero() {
					age = began.Sub(p.At)
				}
				stats.frame(p.Kind == sdk.PacketKeyFrame, len(p.Data), age, time.Since(began), queued)
			}
		case <-statsTick.C:
			stats.flush(false)
		case <-ping.C:
			if err := conn.WritePing(); err != nil {
				break loop
			}
		}
	}

	// Wait for the reader before returning from the upgrade handler.
	conn.CloseConn()
	select {
	case <-readerDone:
	case <-time.After(deviceReaderWait):
	}
}

func writePacket(conn StreamConn, p sdk.Packet) error {
	var tag byte
	switch p.Kind {
	case sdk.PacketMeta:
		b, err := protojson.Marshal(&consolev1.DeviceStreamMeta{
			Type: "meta", Width: int32(p.Meta.Width), Height: int32(p.Meta.Height),
			Name: p.Meta.Name, Codec: p.Meta.Codec,
		})
		if err != nil {
			return err
		}
		return conn.WriteText(b)
	case sdk.PacketDescription:
		tag = types.DeviceFrameDescription
	case sdk.PacketKeyFrame:
		tag = types.DeviceFrameKey
	case sdk.PacketDelta:
		tag = types.DeviceFrameDelta
	default:
		return nil // unknown kinds are skipped, never fatal
	}
	return conn.WriteFrame(tag, p.Data)
}
