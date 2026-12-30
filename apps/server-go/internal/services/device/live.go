package device

import (
	"context"
	"os"
	"path/filepath"
	"sync"
	"time"

	"github.com/Adelodunpeter25/sim-go/sdk"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

const (
	// liveKeep is how long a device's pictures are kept after its last viewer,
	// so one that comes back sees the screen at once. sim-go stops the device
	// side 15s after its last viewer (was 2 minutes); closing our
	// handle at the same mark leaves its session alive a little past ours,
	// so a quick return still reattaches to the running encoder.
	liveKeep         = 15 * time.Second
	liveStartTimeout = 90 * time.Second
	// maxLiveBytes bounds the pictures kept for new viewers, and for one that
	// is behind. One key frame interval (10s) at the apps' bit rates is less.
	maxLiveBytes = 16 << 20
	// replayGap spaces the replays one viewer may ask for.
	replayGap = 3 * time.Second
)

// live is one device's stream, shared by its viewers.
//
// Android cannot be asked for a key frame and sends one every 10 seconds. So
// everything since the last one is kept: a viewer that joins or fell behind
// decodes it quickly instead of waiting for the next.
type live struct {
	svc     *Service
	key     string
	quality sdk.StreamQuality
	ready   chan struct{} // closed once stream or err is set
	stream  *sdk.Stream
	err     error

	mu         sync.Mutex
	meta, desc sdk.Packet
	kept       []sdk.Packet
	keptBytes  int
	viewers    map[*Viewer]struct{}
	idle       *time.Timer
	ended      bool
}

// Viewer is one client of a device's live stream.
type Viewer struct {
	live *live
	wake chan struct{}
	done chan struct{} // closed when the stream ended

	// guarded by live.mu
	queue      []sdk.Packet
	bytes      int
	needKey    bool
	replayedAt time.Time
}

func isPicture(p sdk.Packet) bool {
	return p.Kind == sdk.PacketKeyFrame || p.Kind == sdk.PacketDelta
}

// OpenStream attaches a viewer to a booted device. Call before the
// websocket upgrade so failures can still be plain HTTP errors.
//
// quality only applies when this viewer starts the device session; later
// viewers join the running one as-is.
func (s *Service) OpenStream(ctx context.Context, platform, id string, quality sdk.StreamQuality) (*Viewer, error) {
	key := platform + ":" + id
	// A stream can end between lookup and attach; one retry starts a new one.
	for i := 0; i < 2; i++ {
		s.mu.Lock()
		l, running := s.live[key]
		if !running {
			l = &live{svc: s, key: key, quality: quality, ready: make(chan struct{}), viewers: map[*Viewer]struct{}{}}
			s.live[key] = l
			s.starting++
		}
		s.mu.Unlock()
		if !running {
			go l.start(platform, id)
		}
		select {
		case <-l.ready:
		case <-ctx.Done():
			return nil, ctx.Err()
		}
		if l.err != nil {
			return nil, l.err
		}
		if v := l.attach(); v != nil {
			return v, nil
		}
	}
	return nil, sdk.ErrStreamEnded
}

func (l *live) start(platform, id string) {
	defer crashreport.Recover()
	ctx, cancel := context.WithTimeout(context.Background(), liveStartTimeout)
	defer cancel()
	l.stream, l.err = l.svc.client.StreamWith(ctx, platform, id, l.quality)
	l.svc.mu.Lock()
	l.svc.starting--
	if l.svc.starting == 0 {
		removeStreamLogs()
	}
	if l.err != nil {
		delete(l.svc.live, l.key)
	}
	l.svc.mu.Unlock()
	if l.err == nil {
		l.mu.Lock()
		l.idleLocked()
		l.mu.Unlock()
		go l.run()
	}
	close(l.ready)
}

// removeStreamLogs deletes the log sim-go leaves behind for each stream. It
// reads them only while a stream starts.
func removeStreamLogs() {
	logs, _ := filepath.Glob(filepath.Join(os.TempDir(), "sim-go-scrcpy-*.log"))
	for _, path := range logs {
		_ = os.Remove(path)
	}
}

func (l *live) run() {
	defer crashreport.Recover()
	for p := range l.stream.Packets() {
		l.publish(p)
	}
	l.end()
}

// end detaches everyone. It is safe to call more than once.
func (l *live) end() {
	l.svc.mu.Lock()
	defer l.svc.mu.Unlock()
	l.mu.Lock()
	defer l.mu.Unlock()
	l.endLocked()
}

// endLocked needs svc.mu too.
func (l *live) endLocked() {
	if l.svc.live[l.key] == l {
		delete(l.svc.live, l.key)
	}
	if l.ended {
		return
	}
	l.ended = true
	for v := range l.viewers {
		close(v.done)
	}
	l.viewers, l.kept = nil, nil
	if l.idle != nil {
		l.idle.Stop()
	}
}

// idleLocked closes the stream after liveKeep unless a viewer attaches.
func (l *live) idleLocked() {
	l.idle = time.AfterFunc(liveKeep, func() {
		l.svc.mu.Lock()
		l.mu.Lock()
		if len(l.viewers) == 0 {
			l.endLocked()
		}
		ended := l.ended
		l.mu.Unlock()
		l.svc.mu.Unlock()
		if ended {
			_ = l.stream.Close()
		}
	})
}

func (l *live) attach() *Viewer {
	v := &Viewer{live: l, wake: make(chan struct{}, 1), done: make(chan struct{})}
	l.mu.Lock()
	if l.ended {
		l.mu.Unlock()
		return nil
	}
	if l.idle != nil {
		l.idle.Stop()
		l.idle = nil
	}
	for _, p := range []sdk.Packet{l.meta, l.desc} {
		if p.Kind != 0 {
			v.queue = append(v.queue, p)
		}
	}
	v.replayLocked()
	stale := v.needKey && l.desc.Kind != 0
	l.viewers[v] = struct{}{}
	l.mu.Unlock()
	if stale {
		_ = l.stream.Reset() // iOS can start over with a key frame
	}
	return v
}

func (l *live) publish(p sdk.Packet) {
	l.mu.Lock()
	defer l.mu.Unlock()
	switch p.Kind {
	case sdk.PacketMeta:
		l.meta = p
	case sdk.PacketDescription:
		l.desc = p
		l.kept, l.keptBytes = nil, 0 // undecodable under the new parameters
	case sdk.PacketKeyFrame:
		l.kept, l.keptBytes = []sdk.Packet{p}, len(p.Data)
	case sdk.PacketDelta:
		if len(l.kept) > 0 {
			l.kept, l.keptBytes = append(l.kept, p), l.keptBytes+len(p.Data)
			if l.keptBytes > maxLiveBytes {
				l.kept, l.keptBytes = nil, 0
			}
		}
	}
	for v := range l.viewers {
		v.pushLocked(p)
	}
}

func (v *Viewer) pushLocked(p sdk.Packet) {
	switch p.Kind {
	case sdk.PacketKeyFrame:
		v.dropPicturesLocked()
		v.needKey = false
	case sdk.PacketDelta:
		if v.needKey {
			return
		}
	}
	v.queue, v.bytes = append(v.queue, p), v.bytes+len(p.Data)
	if v.bytes > maxLiveBytes {
		v.dropPicturesLocked()
		v.needKey = true
	}
	v.wakeUp()
}

func (v *Viewer) wakeUp() {
	select {
	case v.wake <- struct{}{}:
	default:
	}
}

func (v *Viewer) dropPicturesLocked() {
	kept := make([]sdk.Packet, 0, 4)
	v.bytes = 0
	for _, p := range v.queue {
		if !isPicture(p) {
			kept, v.bytes = append(kept, p), v.bytes+len(p.Data)
		}
	}
	v.queue = kept
}

func (v *Viewer) replayLocked() {
	v.dropPicturesLocked()
	for _, p := range v.live.kept {
		p.At = time.Time{} // its age says nothing about live latency
		v.queue, v.bytes = append(v.queue, p), v.bytes+len(p.Data)
	}
	v.needKey = len(v.live.kept) == 0
	v.replayedAt = time.Now()
	v.wakeUp()
}

// next takes the oldest waiting packet. behind is how many waited, this one
// included.
func (v *Viewer) next() (p sdk.Packet, behind int, ok bool) {
	v.live.mu.Lock()
	defer v.live.mu.Unlock()
	if len(v.queue) == 0 {
		return p, 0, false
	}
	p, behind = v.queue[0], len(v.queue)
	v.queue, v.bytes = v.queue[1:], v.bytes-len(p.Data)
	return p, behind, true
}

// Input passes one control event on to the device. "replay" is ours: a player
// whose decoder failed starts again from the last key frame.
func (v *Viewer) Input(in sdk.Input) error {
	l := v.live
	switch in.Type {
	case "replay":
		l.mu.Lock()
		defer l.mu.Unlock()
		if time.Since(v.replayedAt) >= replayGap && !l.ended {
			v.replayLocked()
		}
		return nil
	case "reset":
		// On iOS this restarts the video for everyone.
		l.mu.Lock()
		alone := len(l.viewers) == 1
		l.mu.Unlock()
		if !alone {
			return nil
		}
	}
	return l.stream.Input(in)
}

// Name is the device's name.
func (v *Viewer) Name() string { return v.live.stream.Meta().Name }

// Close detaches the viewer.
func (v *Viewer) Close() {
	l := v.live
	l.mu.Lock()
	defer l.mu.Unlock()
	if _, ok := l.viewers[v]; !ok {
		return
	}
	delete(l.viewers, v)
	if len(l.viewers) == 0 {
		l.idleLocked()
	}
}
