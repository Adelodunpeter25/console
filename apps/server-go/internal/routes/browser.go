package routes

import (
	"context"
	_ "embed"
	"sync"
	"time"

	"github.com/MoeForge/moego/json"
	"github.com/fasthttp/websocket"
	"github.com/gofiber/fiber/v3"
	"github.com/valyala/fasthttp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browser"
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

// RegisterBrowserRoutes registers the agent-browser live preview endpoints:
// tab listing, the read-only player page, and the JPEG frame stream.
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
		frames, release, err := mgr.SubscribeTabStream(context.Background(), sessionID, tabID)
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
			go func() {
				for {
					if _, _, err := conn.ReadMessage(); err != nil {
						cancel()
						return
					}
				}
			}()

			size, _ := json.Marshal(map[string]any{"type": "size", "width": 1280, "height": 800})
			if !writeText(string(size)) {
				return
			}

			ping := time.NewTicker(browserPingInterval)
			defer ping.Stop()
			for {
				select {
				case <-ctx.Done():
					return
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
