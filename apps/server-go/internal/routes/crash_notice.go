package routes

import (
	"sync"
	"time"

	"google.golang.org/protobuf/encoding/protojson"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
)

// crashNoticeFor is how long after a crash a device is still told about it.
const crashNoticeFor = 24 * time.Hour

// crashNotice tells every device once that the server crashed and restarted.
// It goes out as each device connects: nobody is connected yet at boot, when a
// published notification would be lost.
type crashNotice struct {
	at     time.Time
	server string

	mu   sync.Mutex
	told map[string]bool
}

// newCrashNotice returns nil, which sends nothing, when there was no crash.
func newCrashNotice(at time.Time, server string) *crashNotice {
	if at.IsZero() {
		return nil
	}
	return &crashNotice{at: at, server: server, told: map[string]bool{}}
}

func (n *crashNotice) send(sse *sseStream, device string, seq int64) error {
	if n == nil || !n.claim(device) {
		return nil
	}
	event := run.ServerCrashedNotification(n.server, time.Since(n.at))
	raw, err := protojson.Marshal(event)
	if err != nil {
		return nil
	}
	err = sendBusEvent(sse, events.Event{
		Seq: seq, Entity: events.EntityNotification, ID: event.Kind, Op: events.OpCreated, Data: string(raw),
	}, nil)
	if err == nil {
		err = sse.Flush()
	}
	if err != nil {
		n.mu.Lock()
		delete(n.told, device)
		n.mu.Unlock()
	}
	return err
}

func (n *crashNotice) claim(device string) bool {
	n.mu.Lock()
	defer n.mu.Unlock()
	if n.told[device] || time.Since(n.at) > crashNoticeFor {
		return false
	}
	n.told[device] = true
	return true
}
