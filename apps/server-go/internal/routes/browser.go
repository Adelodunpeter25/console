package routes

import (
	"context"
	_ "embed"
	"errors"
	"sync/atomic"
	"time"

	"github.com/MoeForge/moego/json"
	"github.com/fasthttp/websocket"
	"github.com/gofiber/fiber/v3"
	"github.com/valyala/fasthttp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browser"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

//go:embed browser_player.html
var browserPlayerHTML string

var browserUpgrader = websocket.FastHTTPUpgrader{
	ReadBufferSize:  1024 * 64,
	WriteBufferSize: 1024 * 256,
	CheckOrigin: func(ctx *fasthttp.RequestCtx) bool {
		return true
	},
}

// browserPingInterval spaces heartbeats: a still page produces no frames, so
// the player needs them to tell a quiet stream from a dead one.
const browserPingInterval = 2 * time.Second

// browserFollowInterval is how often the tabs are checked while the user
// drives, for what a page does by itself.
const browserFollowInterval = 2 * time.Second

// browserProtocol tells a viewer what it may send. From 2 on, that is an "ack"
// for each frame, "hold" before it goes away for a while, and "tap" on a mouse
// up, which is answered with whether a text field has the focus.
const browserProtocol = 2

// maxInputBytes bounds one viewer message; pasted text is the largest.
const maxInputBytes = 1 << 20

func parseViewerMessage(raw []byte) (browser.Input, error) {
	var in browser.Input
	if err := json.Unmarshal(raw, &in); err != nil {
		return in, errors.New("that message is not valid JSON")
	}
	return in, nil
}

// RegisterBrowserRoutes registers the agent-browser live preview endpoints:
// tab listing, the player page, and the JPEG frame stream, which also carries
// the viewer's input while it is in control.
func RegisterBrowserRoutes(app *fiber.App, mgr *browser.Manager) {
	if mgr == nil {
		return
	}

	app.Get("/api/sessions/:id/browser/tabs", func(c fiber.Ctx) error {
		rows := mgr.TabsSnapshot(c.Params("id"))
		if rows == nil {
			rows = []browser.TabRow{}
		}
		return c.JSON(fiber.Map{"success": true, "data": rows})
	})

	app.Get("/api/sessions/:id/browser/player", func(c fiber.Ctx) error {
		c.Set(fiber.HeaderContentType, fiber.MIMETextHTMLCharsetUTF8)
		return c.SendString(browserPlayerHTML)
	})

	app.Get("/api/sessions/:id/browser/ws", func(c fiber.Ctx) error {
		if !websocket.FastHTTPIsWebSocketUpgrade(c.RequestCtx()) {
			return fiber.ErrUpgradeRequired
		}
		sessionID := c.Params("id")
		tabID := c.Query("tab")
		// A client keeps its id across reconnects, and with it its control.
		viewer := c.Query("viewer")
		if viewer == "" {
			viewer = utils.RandomID()
		}
		frames, release, err := mgr.SubscribeTabStream(context.Background(), sessionID, tabID, fiber.Query[int](c, "width"))
		if err != nil {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": err.Error()})
		}

		err = browserUpgrader.Upgrade(c.RequestCtx(), func(conn *websocket.Conn) {
			defer conn.Close()
			defer release()

			write := func(msgType int, data []byte) bool {
				_ = conn.SetWriteDeadline(time.Now().Add(5 * time.Second))
				return conn.WriteMessage(msgType, data) == nil
			}
			writeJSON := func(v any) bool {
				msg, _ := json.Marshal(v)
				return write(websocket.TextMessage, msg)
			}

			ctx, cancel := context.WithCancel(context.Background())
			defer cancel()
			disconnect := mgr.ConnectViewer(sessionID, viewer)
			defer disconnect()
			conn.SetReadLimit(maxInputBytes)
			// The connection is reused once this function returns, and a read
			// still running then brings the whole server down.
			readerDone := make(chan struct{})
			defer func() {
				cancel()
				_ = conn.SetReadDeadline(time.Now())
				<-readerDone
			}()
			inbox := make(chan browser.Input, 256)
			replies := make(chan any, 16)
			viewerInput := &browserInput{
				mgr: mgr, sessionID: sessionID, tabID: tabID, viewer: viewer,
				ctx: ctx, replies: replies, slots: make(chan struct{}, maxInputsWaiting),
			}
			var seen atomic.Int64
			acked := make(chan struct{}, 1)
			go func() {
				defer close(inbox)
				defer crashreport.Recover()
				for {
					_, raw, err := conn.ReadMessage()
					if err != nil {
						cancel()
						return
					}
					in, err := parseViewerMessage(raw)
					switch {
					case err != nil:
						viewerInput.reply(viewerError(err))
					case in.Type == "ack":
						seen.Add(1)
						select {
						case acked <- struct{}{}:
						default:
						}
					default:
						inbox <- in
					}
				}
			}()
			go func() {
				defer close(readerDone)
				defer crashreport.Recover()
				viewerInput.run(inbox)
			}()
			go func() {
				defer crashreport.Recover()
				follow := time.NewTicker(browserFollowInterval)
				defer follow.Stop()
				for {
					select {
					case <-ctx.Done():
						return
					case <-follow.C:
						if state, _ := mgr.ControlState(sessionID, viewer); state == "you" {
							mgr.FollowTabs(sessionID)
						}
					}
				}
			}()
			state, changed := mgr.ControlState(sessionID, viewer)
			writeControl := func(state string) bool {
				return writeJSON(map[string]any{"type": "control", "state": state})
			}

			size := map[string]any{"type": "size", "width": 1280, "height": 800, "protocol": browserProtocol}
			if !writeJSON(size) || !writeControl(state) {
				return
			}

			ping := time.NewTicker(browserPingInterval)
			defer ping.Stop()
			pacer := newFramePacer()
			for {
				// With the viewer behind, frames stay in their channel, which
				// keeps only the newest.
				ready := frames
				if pacer.full() {
					ready = nil
				}
				select {
				case <-ctx.Done():
					return
				case <-changed:
					state, changed = mgr.ControlState(sessionID, viewer)
					if !writeControl(state) {
						return
					}
				case reply := <-replies:
					if !writeJSON(reply) {
						return
					}
				case <-acked:
					pacer.seen(seen.Swap(0), time.Now())
				case <-ping.C:
					if !write(websocket.TextMessage, []byte(`{"type":"ping"}`)) {
						return
					}
				case frame, ok := <-ready:
					for more := ok; more; {
						select {
						case newer, open := <-frames:
							if more = open; open {
								frame = newer
							} else {
								ok = false
							}
						default:
							more = false
						}
					}
					if !ok {
						return
					}
					pacer.sent(time.Now())
					if !write(websocket.BinaryMessage, frame.Data) {
						return
					}
				}
			}
		})
		if err != nil {
			release()
		}
		return err
	})
}
