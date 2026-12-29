// WebSocket streaming endpoint for the Computer tab (/api/computer/ws)
// and embedded player page (/api/computer/player).
package routes

import (
	"context"
	_ "embed"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"sync/atomic"
	"time"

	"github.com/fasthttp/websocket"
	"github.com/gofiber/fiber/v3"
	"github.com/valyala/fasthttp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/computer"
)

//go:embed computer_player.html
var computerPlayerHTML string

var computerUpgrader = websocket.FastHTTPUpgrader{
	ReadBufferSize:  1024 * 64,
	WriteBufferSize: 1024 * 256,
	CheckOrigin: func(ctx *fasthttp.RequestCtx) bool {
		return true
	},
}

const (
	computerPingInterval = 20 * time.Second
	// A viewer that answers no ping for this long is asleep or gone.
	computerPongWait  = 60 * time.Second
	computerWriteWait = 5 * time.Second
)

// RegisterComputerRoutes registers the desktop streaming endpoints.
func RegisterComputerRoutes(app *fiber.App, svc *computer.Service) {
	if svc == nil {
		svc = computer.Default()
	}

	app.Get("/api/computer/player", func(c fiber.Ctx) error {
		c.Set(fiber.HeaderContentType, fiber.MIMETextHTMLCharsetUTF8)
		return c.SendString(computerPlayerHTML)
	})

	app.Get("/api/computer/ws", func(c fiber.Ctx) error {
		if !websocket.FastHTTPIsWebSocketUpgrade(c.RequestCtx()) {
			return fiber.ErrUpgradeRequired
		}

		saver := c.Query("saver") == "1"
		return computerUpgrader.Upgrade(c.RequestCtx(), func(conn *websocket.Conn) {
			defer conn.Close()

			viewer, err := svc.Subscribe(context.Background(), saver)
			if err != nil {
				slog.Error("computer: subscribe failed", "err", err)
				return
			}

			// The connection is recycled when this handler returns, so only
			// this goroutine writes, and the reader has to end first.
			var leaving atomic.Bool
			readerDone := make(chan struct{})
			go func() {
				defer close(readerDone)
				readComputerInput(conn, viewer, &leaving)
			}()
			defer func() {
				viewer.Close()
				leaving.Store(true)
				_ = conn.SetReadDeadline(time.Now())
				<-readerDone
			}()

			ping := time.NewTicker(computerPingInterval)
			defer ping.Stop()
			for {
				msgType, data := websocket.PingMessage, []byte(nil)
				select {
				case m := <-viewer.Messages:
					if m.Frame != nil {
						msgType, data = websocket.BinaryMessage, m.Frame
					} else {
						msgType = websocket.TextMessage
						data, _ = json.Marshal(map[string]string{"type": "clipboard", "text": m.Clipboard})
					}
				case <-ping.C:
				case <-viewer.Done:
					return
				case <-readerDone:
					return
				}
				_ = conn.SetWriteDeadline(time.Now().Add(computerWriteWait))
				if err := conn.WriteMessage(msgType, data); err != nil {
					return
				}
			}
		})
	})
}

func readComputerInput(conn *websocket.Conn, viewer *computer.Viewer, leaving *atomic.Bool) {
	extend := func(string) error {
		err := conn.SetReadDeadline(time.Now().Add(computerPongWait))
		if leaving.Load() {
			err = conn.SetReadDeadline(time.Now())
		}
		return err
	}
	conn.SetPongHandler(extend)
	_ = extend("")
	for {
		msgType, data, err := conn.ReadMessage()
		if err != nil {
			return
		}
		var in computer.Input
		if msgType == websocket.TextMessage && json.Unmarshal(data, &in) == nil {
			viewer.Send(in)
		}
	}
}
