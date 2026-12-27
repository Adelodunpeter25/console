package routes

import (
	"context"
	_ "embed"
	"errors"
	"sync"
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

// maxInputBytes bounds one viewer message; pasted text is the largest.
const maxInputBytes = 1 << 20

// handleViewerMessage applies a take, release or input message.
func handleViewerMessage(mgr *browser.Manager, sessionID, tabID, viewer string, in browser.Input) error {
	switch in.Type {
	case "take":
		if !mgr.TakeControl(sessionID, viewer) {
			return errors.New("another device is in control")
		}
		return nil
	case "release":
		mgr.ReleaseControl(sessionID, viewer)
		return nil
	case "handback":
		mgr.HandBack(sessionID, viewer)
		return nil
	}
	return mgr.SendInput(sessionID, tabID, viewer, in)
}

func parseViewerMessage(raw []byte) (browser.Input, error) {
	var in browser.Input
	if err := json.Unmarshal(raw, &in); err != nil {
		return in, errors.New("that message is not valid JSON")
	}
	return in, nil
}

// mergeable reports whether next can replace or join in: a newer pointer
// position makes an older one pointless, and scrolls add up. Every input waits
// for the page, so on a slow link these would otherwise queue up and make the
// page lag behind the pointer.
func mergeable(in, next browser.Input) bool {
	return in.Type == next.Type && ((in.Type == "mouse" && in.Kind == "move" && next.Kind == "move" && in.Button == next.Button) || in.Type == "wheel")
}

func mergeInput(in, next browser.Input) browser.Input {
	if in.Type == "wheel" {
		next.DX += in.DX
		next.DY += in.DY
	}
	return next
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

			var writeMu sync.Mutex
			write := func(msgType int, data []byte) bool {
				writeMu.Lock()
				defer writeMu.Unlock()
				_ = conn.SetWriteDeadline(time.Now().Add(5 * time.Second))
				return conn.WriteMessage(msgType, data) == nil
			}
			writeText := func(text string) bool {
				return write(websocket.TextMessage, []byte(text))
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
				_ = conn.SetReadDeadline(time.Now())
				<-readerDone
			}()
			inbox := make(chan []byte, 256)
			go func() {
				defer close(inbox)
				defer crashreport.Recover()
				for {
					_, raw, err := conn.ReadMessage()
					if err != nil {
						cancel()
						return
					}
					inbox <- raw
				}
			}()
			go func() {
				defer close(readerDone)
				defer crashreport.Recover()
				apply := func(in browser.Input, err error) bool {
					if err == nil {
						err = handleViewerMessage(mgr, sessionID, tabID, viewer, in)
					}
					if err == nil {
						return true
					}
					msg, _ := json.Marshal(map[string]any{"type": "error", "message": err.Error()})
					if !writeText(string(msg)) {
						cancel()
						return false
					}
					return true
				}
				for raw := range inbox {
					in, err := parseViewerMessage(raw)
					for err == nil {
						select {
						case more, ok := <-inbox:
							if !ok {
								apply(in, nil)
								return
							}
							next, nerr := parseViewerMessage(more)
							if nerr == nil && mergeable(in, next) {
								in = mergeInput(in, next)
								continue
							}
							if !apply(in, nil) {
								return
							}
							in, err = next, nerr
							continue
						default:
						}
						break
					}
					if !apply(in, err) {
						return
					}
				}
			}()
			state, changed := mgr.ControlState(sessionID, viewer)
			writeControl := func(state string) bool {
				msg, _ := json.Marshal(map[string]any{"type": "control", "state": state})
				return writeText(string(msg))
			}

			size, _ := json.Marshal(map[string]any{"type": "size", "width": 1280, "height": 800})
			if !writeText(string(size)) || !writeControl(state) {
				return
			}

			ping := time.NewTicker(browserPingInterval)
			defer ping.Stop()
			for {
				select {
				case <-ctx.Done():
					return
				case <-changed:
					state, changed = mgr.ControlState(sessionID, viewer)
					if !writeControl(state) {
						return
					}
				case <-ping.C:
					if !writeText(`{"type":"ping"}`) {
						return
					}
				case frame, ok := <-frames:
					if !ok {
						return
					}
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
