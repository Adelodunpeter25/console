// Device simulator routes. Logic lives in device.Service; this file
// only parses requests, maps errors to status codes, and adapts fasthttp's
// websocket to device.StreamConn.
package routes

import (
	"errors"
	device "github.com/Adelodunpeter25/console/apps/server-go/internal/services/device"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"sync/atomic"
	"time"

	"github.com/Adelodunpeter25/sim-go/sdk"
	"github.com/fasthttp/websocket"
	"github.com/gofiber/fiber/v3"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

const (
	deviceWriteWait = 10 * time.Second
	deviceMaxInput  = 1 << 20
)

func deviceStatus(err error) int {
	switch {
	case errors.Is(err, device.ErrInvalidPlatform), errors.Is(err, device.ErrBadRequest):
		return fiber.StatusBadRequest
	case errors.Is(err, device.ErrNotFound):
		return fiber.StatusNotFound
	case errors.Is(err, device.ErrUnsupported):
		return fiber.StatusNotImplemented
	}
	return fiber.StatusBadGateway
}

func deviceFail(c fiber.Ctx, err error) error {
	return c.Status(deviceStatus(err)).JSON(fiber.Map{"success": false, "error": err.Error()})
}

func deviceOK(c fiber.Ctx, data any) error {
	return c.JSON(fiber.Map{"success": true, "data": data})
}

func registerDeviceRoutes(app *fiber.App, svc *device.Service) {
	h := app.Group("/api/devices")

	// The stream player page. Clients load the child webview from this URL
	// instead of embedding HTML locally: a same-origin page can always open
	// the `ws://` device stream, which a locally embedded data: URL page
	// cannot.
	h.Get("/player", func(c fiber.Ctx) error {
		c.Set(fiber.HeaderContentType, "text/html; charset=utf-8")
		c.Set(fiber.HeaderCacheControl, "no-store")
		return c.SendString(devicePlayerHTML)
	})

	h.Get("/", func(c fiber.Ctx) error {
		devs, err := svc.List(c.RequestCtx())
		if err != nil {
			return deviceFail(c, err)
		}
		data, err := marshalProtoList(devs)
		if err != nil {
			return deviceFail(c, errors.New("encode failed"))
		}
		return c.JSON(fiber.Map{"success": true, "data": data})
	})

	h.Get("/diagnostics", func(c fiber.Ctx) error {
		raw, err := protoMarshal.Marshal(svc.Diagnostics(c.RequestCtx()))
		if err != nil {
			return deviceFail(c, errors.New("encode failed"))
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	h.Post("/shutdown-all", func(c fiber.Ctx) error {
		if err := svc.ShutdownAll(c.RequestCtx()); err != nil {
			return deviceFail(c, err)
		}
		return deviceOK(c, fiber.Map{})
	})

	h.Post("/:id/boot", func(c fiber.Ctx) error {
		if err := svc.Boot(c.Query("platform"), c.Params("id")); err != nil {
			return deviceFail(c, err)
		}
		return deviceOK(c, fiber.Map{})
	})

	h.Post("/:id/shutdown", func(c fiber.Ctx) error {
		if err := svc.Shutdown(c.RequestCtx(), c.Query("platform"), c.Params("id")); err != nil {
			return deviceFail(c, err)
		}
		return deviceOK(c, fiber.Map{})
	})

	h.Post("/:id/open-app", func(c fiber.Ctx) error {
		var body consolev1.DeviceOpenAppRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &body); err != nil {
			return deviceFail(c, errors.Join(device.ErrBadRequest, err))
		}
		out, err := svc.OpenApp(c.RequestCtx(), c.Query("platform"), c.Params("id"), body.GetApp())
		if err != nil {
			return deviceFail(c, err)
		}
		raw, err := protoMarshal.Marshal(&consolev1.DeviceOpenAppResponse{Output: out})
		if err != nil {
			return deviceFail(c, errors.New("encode failed"))
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	h.Post("/:id/interact", func(c fiber.Ctx) error {
		var action consolev1.DeviceActionRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &action); err != nil {
			return deviceFail(c, errors.Join(device.ErrBadRequest, err))
		}
		if err := svc.Interact(c.RequestCtx(), c.Query("platform"), c.Params("id"), &action); err != nil {
			return deviceFail(c, err)
		}
		return deviceOK(c, fiber.Map{})
	})

	h.Get("/:id/screenshot", func(c fiber.Ctx) error {
		png, err := svc.Screenshot(c.RequestCtx(), c.Query("platform"), c.Params("id"))
		if err != nil {
			return deviceFail(c, err)
		}
		c.Set(fiber.HeaderContentType, "image/png")
		return c.Send(png)
	})

	h.Get("/:id/stream", func(c fiber.Ctx) error {
		// Attach before upgrading so not-booted / bad platform stay HTTP errors.
		viewer, err := svc.OpenStream(c.RequestCtx(), c.Query("platform"), c.Params("id"), sdk.ParseQuality(func(k string) string { return c.Query(k) }))
		if err != nil {
			return deviceFail(c, err)
		}
		wsErr := upgrader.Upgrade(c.RequestCtx(), func(conn *websocket.Conn) {
			defer conn.Close()
			defer func() {
				if r := recover(); r != nil {
					slog.Error("device stream panic", "panic", r)
				}
			}()
			device.PumpStream(newDeviceWSConn(conn), viewer)
		})
		if wsErr != nil {
			viewer.Close()
			return deviceFail(c, errors.Join(device.ErrBadRequest, wsErr))
		}
		return nil
	})
}

// deviceWSConn adapts fasthttp/websocket to device.StreamConn.
type deviceWSConn struct {
	conn     *websocket.Conn
	stopping atomic.Bool
}

func newDeviceWSConn(conn *websocket.Conn) *deviceWSConn {
	w := &deviceWSConn{conn: conn}
	conn.SetReadLimit(deviceMaxInput)
	_ = w.extendRead()
	conn.SetPongHandler(func(string) error { return w.extendRead() })
	return w
}

func (w *deviceWSConn) extendRead() error {
	err := w.conn.SetReadDeadline(time.Now().Add(device.DeviceStreamPongTTL))
	if w.stopping.Load() {
		err = w.conn.SetReadDeadline(time.Now())
	}
	return err
}

func (w *deviceWSConn) write(kind int, data []byte) error {
	_ = w.conn.SetWriteDeadline(time.Now().Add(deviceWriteWait))
	return w.conn.WriteMessage(kind, data)
}

func (w *deviceWSConn) WriteText(data []byte) error { return w.write(websocket.TextMessage, data) }
func (w *deviceWSConn) WriteFrame(tag byte, data []byte) error {
	_ = w.conn.SetWriteDeadline(time.Now().Add(deviceWriteWait))
	mw, err := w.conn.NextWriter(websocket.BinaryMessage)
	if err != nil {
		return err
	}
	if _, err := mw.Write([]byte{tag}); err != nil {
		_ = mw.Close()
		return err
	}
	if _, err := mw.Write(data); err != nil {
		_ = mw.Close()
		return err
	}
	return mw.Close()
}
func (w *deviceWSConn) WritePing() error { return w.write(websocket.PingMessage, nil) }

func (w *deviceWSConn) WriteClose() error {
	return w.write(websocket.CloseMessage, websocket.FormatCloseMessage(websocket.CloseNormalClosure, ""))
}

// StopReading ends a blocked ReadText. PumpStream calls it before returning
// from the upgrade handler: fasthttp releases the hijacked connection on
// return, and a read that outlives the handler dereferences a released conn
// and crashes the server (seen in production as a SIGSEGV inside fasthttp's
// hijackConn). Closing would not do: fasthttp ignores it until the handler
// returns.
func (w *deviceWSConn) StopReading() {
	w.stopping.Store(true)
	_ = w.conn.SetReadDeadline(time.Now())
}

func (w *deviceWSConn) ReadText() ([]byte, error) {
	for {
		typ, data, err := w.conn.ReadMessage()
		if err != nil {
			return nil, err
		}
		_ = w.extendRead()
		if typ == websocket.TextMessage {
			return data, nil
		}
	}
}
