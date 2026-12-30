// Package events is the server-wide realtime bus behind GET /api/events.
//
// One bus per server process: every write layer publishes here, and every
// connected client receives one sequenced stream. The bus keeps a bounded
// ring so a reconnecting client resumes with ?since=; a cursor that fell out
// of the ring or came from a previous process is answered with reset instead
// of replay.
package events

import (
	"crypto/rand"
	"encoding/hex"
	"log/slog"
	"sync"
	"time"

	"github.com/MoeForge/moego/json"
)

// Entity operations carried by Event.Op.
const (
	OpCreated = "created"
	OpUpdated = "updated"
	OpDeleted = "deleted"
)

// Entity kinds published by the stores.
const (
	EntitySession             = "session"
	EntityProject             = "project"
	EntityMessage             = "message"
	EntityRun                 = "run"
	EntityNotification        = "notification"
	EntityPort                = "port"
	EntityAutomation          = "automation"
	EntityWebhook             = "webhook"
	EntityPrompt              = "prompt"
	EntityDraft               = "draft"
	EntitySessionPullRequests = "session_pull_requests"
	EntitySessionFileChanges  = "session_file_changes"
	// EntitySessionChildren says that the sessions below one changed, those that
	// are in no list included. The id is that of the session above.
	EntitySessionChildren = "session_children"
	// EntityJob and EntityMcpServer carry no payload: a client waiting on one
	// refetches it.
	EntityJob       = "job"
	EntityMcpServer = "mcp_server"
)

const (
	// ringSize is how many recent events a reconnect can replay. Big enough
	// for a burst of writes between a client's fetch and its subscribe.
	ringSize = 500
	// subBuffer bounds one subscriber's pending events. Reaching it means
	// the client stopped reading, so it is dropped and reconnects later.
	subBuffer = 1024
	// versionCap bounds the per-entity counter table. Dropping old entries
	// is safe: a new version is always the current wall clock, which is
	// past every version handed out before.
	versionCap = 1 << 16
)

// Event is one bus frame. Seq and Version are assigned by the bus.
type Event struct {
	Seq       int64
	Entity    string
	ID        string
	Op        string
	Version   int64
	ProjectID string
	Origin    string
	// Data is raw JSON text for a cheap payload; empty means the client
	// fetches the entity by id.
	Data string
	// LiveOnly events are broadcast but never buffered for replay. Ephemeral
	// signals (a notification banner) must not fire again after a reconnect.
	LiveOnly bool
}

// Bus broadcasts events to live subscribers and keeps a bounded ring for
// replay. Safe for concurrent use.
type Bus struct {
	mu  sync.Mutex
	seq int64
	// floor is the oldest cursor the ring can still replay from: the start of
	// this bus, then the last event dropped from the ring.
	floor    int64
	buf      []Event
	subs     map[string]chan Event
	versions map[string]int64
}

// NewBus creates an empty bus. The sequence starts at the wall clock in
// nanoseconds so a cursor kept from a previous process is always behind this
// bus's first sequence and is reset, rather than replaying a partial range.
func NewBus() *Bus {
	start := time.Now().UnixNano()
	return &Bus{
		seq:      start,
		floor:    start,
		subs:     map[string]chan Event{},
		versions: map[string]int64{},
	}
}

// Subscription is one live feed. The bus closes C when it drops the client.
type Subscription struct {
	ID string
	C  <-chan Event
}

// Snapshot is what a subscriber gets on connect: the live feed plus either
// buffered replay or a reset instruction.
type Snapshot struct {
	Sub    *Subscription
	Replay []Event
	Reset  bool
	// Seq is the bus sequence at subscribe time; a reset frames that value
	// so the client resumes from it after refetching.
	Seq int64
}

// Seq reports the latest assigned sequence.
func (b *Bus) Seq() int64 {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.seq
}

// Publish assigns the next sequence and per-entity version, then delivers to
// every live subscriber.
func (b *Bus) Publish(e Event) Event {
	b.mu.Lock()
	defer b.mu.Unlock()

	b.seq++
	e.Seq = b.seq
	e.Version = b.nextVersionLocked(e.Entity, e.ID)
	if e.LiveOnly {
		// Ephemeral: deliver now, keep out of the replay ring.
		b.deliverLocked(e)
		return e
	}
	b.buf = append(b.buf, e)
	if len(b.buf) > ringSize {
		excess := len(b.buf) - ringSize
		b.floor = b.buf[excess-1].Seq
		for i := 0; i < excess; i++ {
			b.buf[i] = Event{}
		}
		b.buf = b.buf[excess:]
	}
	b.deliverLocked(e)
	return e
}

// deliverLocked pushes one event to every live subscriber and drops the ones
// that stopped reading. Caller holds the lock.
func (b *Bus) deliverLocked(e Event) {
	for id, ch := range b.subs {
		select {
		case ch <- e:
		default:
			slog.Warn("event bus: subscriber stopped reading, dropping", "sub", id)
			delete(b.subs, id)
			close(ch)
		}
	}
}

// nextVersionLocked makes versions monotonic per entity id. The wall clock
// keeps them increasing across a restart, when the in-memory table is gone.
func (b *Bus) nextVersionLocked(entity, id string) int64 {
	key := entity + "\x00" + id
	v := time.Now().UnixMilli()
	if prev, ok := b.versions[key]; ok && prev >= v {
		v = prev + 1
	}
	if len(b.versions) >= versionCap {
		dropped := 0
		for k := range b.versions {
			if k == key {
				continue
			}
			delete(b.versions, k)
			dropped++
			if dropped >= versionCap/2 {
				break
			}
		}
	}
	b.versions[key] = v
	return v
}

// Subscribe registers a live subscriber. A nil since starts from now; a
// non-nil since replays newer ring events, or reports reset when the cursor
// is outside the ring. Replay and subscription happen under one lock, so no
// event can slip between them.
func (b *Bus) Subscribe(since *int64) Snapshot {
	b.mu.Lock()
	defer b.mu.Unlock()

	snap := Snapshot{Seq: b.seq}
	if since != nil {
		snap.Reset = *since > b.seq || *since < b.floor
		if !snap.Reset {
			for _, e := range b.buf {
				if e.Seq > *since {
					snap.Replay = append(snap.Replay, e)
				}
			}
		}
	}

	ch := make(chan Event, subBuffer)
	id := newSubID()
	b.subs[id] = ch
	snap.Sub = &Subscription{ID: id, C: ch}
	return snap
}

// Unsubscribe drops a subscriber and closes its channel. Safe to call twice.
func (b *Bus) Unsubscribe(id string) {
	b.mu.Lock()
	defer b.mu.Unlock()
	if ch, ok := b.subs[id]; ok {
		delete(b.subs, id)
		close(ch)
	}
}

// Default is the process-wide bus.
var Default = NewBus()

// Publish emits one event through the default bus.
func Publish(entity, id, op, data string) {
	Default.Publish(Event{Entity: entity, ID: id, Op: op, Data: data})
}

// PublishFrom emits an event tagged with the writing device, so that device
// can skip its own echo. An empty origin behaves like Publish.
func PublishFrom(origin, entity, id, op, data string) {
	if origin == "" {
		Publish(entity, id, op, data)
		return
	}
	Default.Publish(Event{Entity: entity, ID: id, Op: op, Data: data, Origin: origin})
}

// PublishLive emits an ephemeral event: live subscribers see it now, but it is
// not kept for replay. Notification banners use this so a reconnect does not
// re-show old ones.
func PublishLive(entity, id, op, data string) {
	Default.Publish(Event{Entity: entity, ID: id, Op: op, Data: data, LiveOnly: true})
}

// PublishValue is Publish with a payload marshalled to JSON text. A payload
// that cannot encode is dropped rather than published as an empty object.
func PublishValue(entity, id, op string, v any) {
	raw, err := json.Marshal(v)
	if err != nil {
		Publish(entity, id, op, "")
		return
	}
	Publish(entity, id, op, string(raw))
}

// OpFor maps a store's finer-grained event kind onto the bus vocabulary.
func OpFor(kind string) string {
	switch kind {
	case OpCreated, OpUpdated, OpDeleted:
		return kind
	default:
		return OpUpdated
	}
}

// CurrentSeq reports the default bus sequence.
func CurrentSeq() int64 { return Default.Seq() }

func newSubID() string {
	b := make([]byte, 8)
	if _, err := rand.Read(b); err != nil {
		panic(err)
	}
	return "sub_" + hex.EncodeToString(b)
}
