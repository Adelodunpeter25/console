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
	// Max wait for the read goroutine before the upgrade handler returns. The
	// unblocked read normally errors out in milliseconds.
	deviceReaderWait = 5 * time.Second
	// A player skips to the next key frame when its decoder has more than 4
	// pictures waiting, unless it is told that they are a catch-up.
	replayNotice = 4
)

// deviceListTTL is how long the agent's actions reuse a device list: every
// fresh one runs adb several times.
const deviceListTTL = 10 * time.Second

type Service struct {
	client *sdk.Client

	mu       sync.Mutex
	live     map[string]*live
	starting int
	devices  []sdk.Device
	listedAt time.Time
	// booted holds the devices this server started while shutdownAfter was
	// set, by the id asked for, and used when each device was last used.
	booted        map[string]bool
	used          map[string]time.Time
	shutdownAfter func() time.Duration
	stop          func()
}

func NewService() *Service {
	return &Service{client: sdk.New(), live: map[string]*live{}, booted: map[string]bool{}, used: map[string]time.Time{}}
}

// Client exposes the shared SDK client so the agent's sim kernel drives the
// same devices and pooled helpers as the live view.
func (s *Service) Client() *sdk.Client { return s.client }

// Close tears down pooled helpers (idb companions, stream sessions).
func (s *Service) Close() error {
	s.mu.Lock()
	stop := s.stop
	s.mu.Unlock()
	if stop != nil {
		stop()
	}
	return s.client.Close()
}

// Devices lists every device from the platforms' tools.
func (s *Service) Devices(ctx context.Context) ([]sdk.Device, error) {
	devs, err := s.client.ListAll(ctx)
	if err != nil {
		return nil, err
	}
	s.mu.Lock()
	s.devices, s.listedAt = devs, time.Now()
	s.mu.Unlock()
	return devs, nil
}

// RecentDevices is Devices, or a list a few seconds old (cached is true).
func (s *Service) RecentDevices(ctx context.Context) (devs []sdk.Device, cached bool, err error) {
	s.mu.Lock()
	devs, cached = s.devices, time.Since(s.listedAt) < deviceListTTL
	s.mu.Unlock()
	if cached {
		return devs, true, nil
	}
	devs, err = s.Devices(ctx)
	return devs, false, err
}

// ForgetDevices makes the next RecentDevices list them again.
func (s *Service) ForgetDevices() {
	s.mu.Lock()
	s.listedAt = time.Time{}
	s.mu.Unlock()
}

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
	devs, err := s.Devices(ctx)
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

// Boot validates the platform, then boots in the background: Android waits
// for boot_completed (minutes), so callers poll List instead of blocking.
// Devices are slimmed as part of boot to keep the simulator lightweight.
func (s *Service) Boot(platform, id string) error {
	if _, err := s.client.Driver(platform); err != nil {
		return fmt.Errorf("%w: %v", ErrInvalidPlatform, err)
	}
	go func() {
		defer crashreport.Recover()
		ctx, cancel := context.WithTimeout(context.Background(), deviceBootTimeout)
		defer cancel()
		if err := s.BootAndWait(ctx, platform, id, true, nil); err != nil {
			slog.Warn("device boot failed", "platform", platform, "id", id, "error", err)
		}
	}()
	return nil
}

// BootAndWait boots a device and waits until it is ready. env carries
// per-boot overrides (already allowlisted by the caller); nil is a plain boot.
func (s *Service) BootAndWait(ctx context.Context, platform, id string, slim bool, env map[string]string) error {
	defer s.ForgetDevices()
	running, _ := s.client.IsBooted(ctx, platform, id)
	err := s.client.BootWith(ctx, platform, id, sdk.BootOptions{Slim: slim, Env: env})
	s.mu.Lock()
	after := s.shutdownAfter
	s.mu.Unlock()
	if !running && after != nil && after() > 0 {
		if now, _ := s.client.IsBooted(ctx, platform, id); now {
			s.mu.Lock()
			s.booted[id], s.used[id] = true, time.Now()
			s.mu.Unlock()
		}
	}
	return err
}

func (s *Service) Shutdown(ctx context.Context, platform, id string) error {
	defer s.ForgetDevices()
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
		if err := s.Shutdown(ctx, d.Platform, d.ID); err != nil {
			errs = append(errs, fmt.Errorf("%s: %w", d.Name, err))
		}
	}
	return errors.Join(errs...)
}

// OpenApp installs a package path (.apk/.app) or launches a bundle/package id.
func (s *Service) OpenApp(ctx context.Context, platform, id, app string) (string, error) {
	s.Used(id)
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
	s.Used(id)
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

// StreamConn is the slice of a websocket the pump needs. Writes happen
// only from PumpStream's goroutine; ReadText is called from another.
type StreamConn interface {
	WriteText(data []byte) error
	// WriteFrame sends tag followed by data as one binary message without
	// copying data: it is shared between viewers.
	WriteFrame(tag byte, data []byte) error
	WritePing() error
	WriteClose() error
	// StopReading ends a blocked ReadText.
	StopReading()
	// ReadText blocks for the next text frame; non-text frames are skipped
	// by the adapter. Any error ends the stream.
	ReadText() ([]byte, error)
}

// PumpStream serves one viewer until either side ends. Wire:
//
//	server -> viewer  text    DeviceStreamMeta
//	server -> viewer  text    {"type":"replay","frames":n}: n pictures follow
//	                          at once, to catch up with the live screen
//	server -> viewer  binary  [tag] payload (description | key | delta)
//	viewer -> server  text    sdk.Input JSON, or {"type":"replay"}
//
// plus a ping every ~54s. Closes v.
//
// Lifecycle discipline (this used to crash the whole server): the reader
// below runs on the hijacked fasthttp connection, which is released the
// moment the upgrade handler returns. So on every exit path the handler
// first stops the reader's pending read, then waits for it before
// returning. The reader additionally recovers hard from its own panics as
// defense in depth: a goroutine panic would take the whole daemon down.
func PumpStream(conn StreamConn, v *Viewer) {
	device := v.Name()
	stats := newStreamStats(device)
	defer func() { stats.flush(true) }()
	defer v.Close()

	readerDone := make(chan struct{})
	go func() {
		defer crashreport.Recover()
		defer close(readerDone)
		defer func() {
			if r := recover(); r != nil {
				slog.Error("device stream reader panic", "panic", r)
			}
		}()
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
			_ = v.Input(in)
		}
	}()

	writeViewer(conn, v, stats, readerDone)

	// Wait for the reader before returning from the upgrade handler.
	conn.StopReading()
	select {
	case <-readerDone:
	case <-time.After(deviceReaderWait):
	}
}

func writeViewer(conn StreamConn, v *Viewer, stats *streamStats, readerDone <-chan struct{}) {
	ping := time.NewTicker(deviceStreamPing)
	defer ping.Stop()
	statsTick := time.NewTicker(deviceStatsEvery)
	defer statsTick.Stop()
	announced := 0
	for {
		// A long catch-up must not hold up the pings.
		select {
		case <-readerDone:
			return
		case <-ping.C:
			if conn.WritePing() != nil {
				return
			}
		case <-statsTick.C:
			stats.flush(false)
		default:
		}
		p, behind, ok := v.next()
		if !ok {
			announced = 0
			select {
			case <-v.wake:
			case <-v.done:
				_ = conn.WriteClose()
				return
			case <-readerDone:
				return
			case <-ping.C:
				if conn.WritePing() != nil {
					return
				}
			case <-statsTick.C:
				stats.flush(false)
			}
			continue
		}
		if !isPicture(p) {
			if writePacket(conn, p) != nil {
				return
			}
			continue
		}
		if p.Kind == sdk.PacketKeyFrame {
			announced = 0
		}
		if behind > replayNotice && announced == 0 {
			announced = behind
			if conn.WriteText([]byte(fmt.Sprintf(`{"type":"replay","frames":%d}`, behind))) != nil {
				return
			}
		}
		if announced > 0 {
			announced--
		}
		began := time.Now()
		if writePacket(conn, p) != nil {
			return
		}
		var age time.Duration
		if !p.At.IsZero() {
			age = began.Sub(p.At)
		}
		stats.frame(p.Kind == sdk.PacketKeyFrame, len(p.Data), age, time.Since(began), behind-1)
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
