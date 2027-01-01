// Realtime event stream: one SSE connection per server carrying every write.
//
// Clients fetch their lists (which report the bus seq at fetch time), then
// open this stream with ?since=<seq> so nothing written in between is lost.
package routes

import (
	"errors"
	"fmt"
	"sync"
	"time"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v3"
	"google.golang.org/protobuf/proto"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/auth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/slowpath"
)

// sessionHeaderJSON returns a chat's current header as GET
// /api/sessions/:id/header encodes it, or "" when there is none.
type sessionHeaderJSON func(sessionID string) string

// headerCache shares one header read among every connected stream: each
// stream sends the same event, and without it each one read the database.
type headerCache struct {
	read    sessionHeaderJSON
	mu      sync.Mutex
	entries map[string]cachedHeader
}

type cachedHeader struct {
	version int64
	data    string
}

const headerCacheCap = 1024

func newHeaderCache(read sessionHeaderJSON) *headerCache {
	return &headerCache{read: read, entries: map[string]cachedHeader{}}
}

// get returns the header as of version or later. A replayed older event gets
// whatever is cached for a newer one, which is still current state.
func (h *headerCache) get(sessionID string, version int64) string {
	h.mu.Lock()
	cached, ok := h.entries[sessionID]
	h.mu.Unlock()
	if ok && cached.version >= version {
		return cached.data
	}
	data := h.read(sessionID)
	h.mu.Lock()
	if cur, ok := h.entries[sessionID]; !ok || cur.version < version {
		if len(h.entries) >= headerCacheCap {
			clear(h.entries)
		}
		h.entries[sessionID] = cachedHeader{version: version, data: data}
	}
	h.mu.Unlock()
	return data
}

func RegisterEventRoutes(app *fiber.App, authenticator authManager, crash *crashNotice, readHeader sessionHeaderJSON) {
	header := newHeaderCache(readHeader).get
	app.Get("/api/events", func(c fiber.Ctx) error {
		// The stream outlives the request that opened it, so the credential
		// is captured here and validated on every ping: a device revoked
		// while connected loses the stream within one interval.
		credential := bearer(c)
		device, _ := c.Locals("authenticatedDeviceID").(string)
		var since *int64
		if raw := c.Query("since"); raw != "" {
			v, err := parseSince(raw)
			if err != nil {
				return fail400(c, fmt.Errorf("Invalid since."))
			}
			since = &v
		}
		pingEvery := negotiatePing(c)
		streamSSEFrom(c, slowpath.SourceEventBus, func(sse *sseStream) {
			snap := events.Default.Subscribe(since)
			defer events.Default.Unsubscribe(snap.Sub.ID)

			// One heartbeat before anything else: fasthttp writes the
			// response headers on the first flush, so an idle bus would
			// otherwise leave a client with no response at all until the
			// first event or the ping interval — indistinguishable from a
			// connection that never opened.
			if err := sse.Ping(); err != nil {
				return
			}
			if snap.Reset {
				if err := sendBusJSON(sse, "reset", snap.Seq, &consolev1.BusReset{Seq: snap.Seq}); err != nil {
					return
				}
			}
			for _, e := range latestBusEvents(snap.Replay) {
				if err := sendBusEvent(sse, e, header); err != nil {
					return
				}
			}
			if err := crash.send(sse, device, snap.Seq); err != nil {
				return
			}
			if err := sse.Flush(); err != nil {
				return
			}

			ping := time.NewTicker(pingEvery)
			defer ping.Stop()
			for {
				select {
				case <-sse.Done():
					return
				case <-ping.C:
					if _, err := authenticator.AuthenticateStream(credential); err != nil {
						if !errors.Is(err, auth.ErrStorageUnavailable) {
							return
						}
					}
					if err := sse.Ping(); err != nil {
						return
					}
				case e, ok := <-snap.Sub.C:
					if !ok {
						return
					}
					// Drain what is already queued, then flush once: a burst
					// of writes (a run appending messages) costs one syscall
					// and repeats of the same change collapse.
					batch := []events.Event{e}
					closed := false
					for more := true; more && !closed; {
						select {
						case next, ok := <-snap.Sub.C:
							if ok {
								batch = append(batch, next)
							} else {
								closed = true
							}
						default:
							more = false
						}
					}
					for _, e := range latestBusEvents(batch) {
						if err := sendBusEvent(sse, e, header); err != nil {
							return
						}
					}
					if err := sse.Flush(); err != nil {
						return
					}
					if closed {
						return
					}
				}
			}
		})
		return nil
	})
}

// latestBusEvents drops an "updated" event that a later one in the same batch
// repeats: clients answer these by reading the entity's current state, so only
// the last matters. Events from different devices are kept apart because a
// device skips its own echoes.
func latestBusEvents(batch []events.Event) []events.Event {
	type key struct{ entity, id, origin string }
	last := map[key]int{}
	repeats := func(e events.Event) bool {
		if e.Op != events.OpUpdated || e.Data != "" {
			return false
		}
		switch e.Entity {
		case events.EntitySession, events.EntitySessionFileChanges, events.EntitySessionPullRequests:
			return true
		}
		return false
	}
	for i, e := range batch {
		if repeats(e) {
			last[key{e.Entity, e.ID, e.Origin}] = i
		}
	}
	out := make([]events.Event, 0, len(batch))
	for i, e := range batch {
		if repeats(e) && last[key{e.Entity, e.ID, e.Origin}] != i {
			continue
		}
		out = append(out, e)
	}
	return out
}

func sendBusEvent(sse *sseStream, e events.Event, header func(sessionID string, version int64) string) error {
	// The header rides along so clients need no request per change. Read now
	// rather than at publish time: a replayed event then carries current state.
	if e.Entity == events.EntitySession && e.Op != events.OpDeleted && e.Data == "" {
		e.Data = header(e.ID, e.Version)
	}
	msg := &consolev1.BusEvent{
		Seq:     e.Seq,
		Entity:  e.Entity,
		Id:      e.ID,
		Op:      e.Op,
		Version: e.Version,
	}
	if e.ProjectID != "" {
		msg.ProjectId = &e.ProjectID
	}
	if e.Origin != "" {
		msg.Origin = &e.Origin
	}
	if e.Data != "" {
		msg.Data = &e.Data
	}
	return sendBusJSON(sse, "bus", e.Seq, msg)
}

// sendBusJSON encodes with protojson (the clients' canonical decoder) and
// hands the raw bytes to the SSE writer, which adds the resume id line.
func sendBusJSON(sse *sseStream, name string, seq int64, msg proto.Message) error {
	raw, err := protoMarshal.Marshal(msg)
	if err != nil {
		return err
	}
	return sse.SendSeqJSON(name, seq, json.RawMessage(raw))
}
