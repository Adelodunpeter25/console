// Realtime event stream: one SSE connection per server carrying every write.
//
// Clients fetch their lists (which report the bus seq at fetch time), then
// open this stream with ?since=<seq> so nothing written in between is lost.
package routes

import (
	"errors"
	"fmt"
	"time"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v3"
	"google.golang.org/protobuf/proto"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/auth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/slowpath"
)

// busPingInterval spaces heartbeats through quiet stretches.
const busPingInterval = 15 * time.Second

func RegisterEventRoutes(app *fiber.App, authenticator authManager) {
	app.Get("/api/events", func(c fiber.Ctx) error {
		// The stream outlives the request that opened it, so the credential
		// is captured here and validated on every ping: a device revoked
		// while connected loses the stream within one interval.
		credential := bearer(c)
		var since *int64
		if raw := c.Query("since"); raw != "" {
			v, err := parseSince(raw)
			if err != nil {
				return fail400(c, fmt.Errorf("Invalid since."))
			}
			since = &v
		}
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
			for _, e := range snap.Replay {
				if err := sendBusEvent(sse, e); err != nil {
					return
				}
			}
			if err := sse.Flush(); err != nil {
				return
			}

			ping := time.NewTicker(busPingInterval)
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
					if err := sendBusEvent(sse, e); err != nil {
						return
					}
					// Drain what is already queued, then flush once: a burst
					// of writes (a run appending messages) costs one syscall.
					for more := true; more; {
						select {
						case next, ok := <-snap.Sub.C:
							if !ok {
								_ = sse.Flush()
								return
							}
							if err := sendBusEvent(sse, next); err != nil {
								return
							}
						default:
							more = false
						}
					}
					if err := sse.Flush(); err != nil {
						return
					}
				}
			}
		})
		return nil
	})
}

func sendBusEvent(sse *sseStream, e events.Event) error {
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
