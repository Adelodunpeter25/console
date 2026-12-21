// WebSocket streaming endpoint for the Computer tab (/api/computer/ws)
// and embedded player page (/api/computer/player).
package routes

import (
	"context"
	_ "embed"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"sync"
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

type computerInMsg struct {
	Type   string `json:"type"`
	X      int32  `json:"x,omitempty"`
	Y      int32  `json:"y,omitempty"`
	Mask   uint32 `json:"mask,omitempty"`
	Wheel  int32  `json:"wheel,omitempty"`
	Keysym uint32 `json:"keysym,omitempty"`
	Down   bool   `json:"down,omitempty"`
	Width  uint32 `json:"width,omitempty"`
	Height uint32 `json:"height,omitempty"`
	Text   string `json:"text,omitempty"`
}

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

			var writeMu sync.Mutex
			ctx, cancel := context.WithCancel(context.Background())
			defer cancel()

			write := func(msgType int, data []byte) {
				writeMu.Lock()
				defer writeMu.Unlock()
				_ = conn.SetWriteDeadline(time.Now().Add(5 * time.Second))
				_ = conn.WriteMessage(msgType, data)
			}

			writeText := func(text string) {
				msg, err := json.Marshal(map[string]string{"type": "clipboard", "text": text})
				if err != nil {
					return
				}
				write(websocket.TextMessage, msg)
			}

			// Frames must reach the viewer in order and unreduced: H.264 deltas
			// reference the frames before them, so dropping one out of the
			// middle of a GOP corrupts every frame after it until the next key
			// frame. Any throttling belongs on the viewer, which can resync.
			unsub, err := svc.Subscribe(ctx, func(kind uint32, data []byte) {
				write(websocket.BinaryMessage, data)
			}, writeText, saver)
			if err != nil {
				slog.Error("computer: subscribe failed", "err", err)
				return
			}
			defer unsub()
			if text, ok := svc.LastClipboard(); ok {
				writeText(text)
			}

			for {
				msgType, msgBytes, err := conn.ReadMessage()
				if err != nil {
					break
				}

				if msgType == websocket.TextMessage {
					var in computerInMsg
					if err := json.Unmarshal(msgBytes, &in); err != nil {
						continue
					}

					switch in.Type {
					case "mouse":
						_ = svc.SendMouse(in.X, in.Y, in.Mask, in.Wheel)
					case "key":
						_ = svc.SendKey(in.Keysym, in.Down)
					case "resize":
						if in.Width > 0 && in.Height > 0 {
							_ = svc.Resize(in.Width, in.Height)
						}
					case "clipboard":
						if svc.ClipboardSupported() {
							_ = svc.SetClipboard(in.Text)
						} else {
							// The old three-argument libvoxl has no clipboard;
							// clear the browser's optimistic copy immediately.
							writeText("")
						}
					}
				}
			}
		})
	})
}
