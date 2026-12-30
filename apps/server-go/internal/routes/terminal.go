// Terminal WebSocket endpoint (/api/terminals): JSON frames
// {spawned|output|exit|error} server→client, {input|resize|kill}
// client→server, plus the ?proto=binary tag-byte framing.
//
// Ninth domain on the shared protobuf schema. Control frames are built
// from console.v1 generated types in the oneof shape ({"spawned":{...}});
// raw PTY bytes and the binary tag framing are untouched.
package routes

import (
	"fmt"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"strconv"
	"sync"
	"time"

	"github.com/fasthttp/websocket"
	"github.com/gofiber/fiber/v3"
	"github.com/valyala/fasthttp"
	"google.golang.org/protobuf/proto"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	terminalsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

const (
	terminalOutputFrameTag = 0x01
	terminalInputFrameTag  = 0x01
	maxTerminalFrameBytes  = 1024 * 1024
	// Mirror Bun's write() guard: one giant paste must not become one giant
	// ptmx write.
	maxTerminalInputBytes = 256 * 1024

	// slowTerminalSpawn and slowTerminalFirstOutput are when a terminal's
	// start is worth a log line. A healthy start takes well under 100 ms.
	slowTerminalSpawn       = 500 * time.Millisecond
	slowTerminalFirstOutput = time.Second
)

// Pooled binary frame buffers (payload + 1 tag byte). Coalesced flushes cap
// payloads at 64KB, so pooled buffers stay bounded and per-read allocations
// disappear under burst output.
var terminalFramePool = sync.Pool{
	New: func() any {
		buf := make([]byte, 0, 64*1024+1)
		return &buf
	},
}

var upgrader = websocket.FastHTTPUpgrader{
	CheckOrigin: func(ctx *fasthttp.RequestCtx) bool { return true },
}

func RegisterTerminalRoutes(app *fiber.App, ptyManager *terminalsvc.PtyManager) {
	app.Get("/api/terminals", func(c fiber.Ctx) error {
		params, perr := parseSpawnParams(
			c.Query("cwd"), c.Query("shell"), c.Query("label"),
			c.Query("cols"), c.Query("rows"), c.Query("proto"))
		if perr != nil {
			return fiber.NewError(fiber.StatusBadRequest, perr.Error())
		}
		params.SessionID = c.Query("session")
		// Upgrade hijacks the connection; the handler owns it afterwards.
		err := upgrader.Upgrade(c.RequestCtx(), func(conn *websocket.Conn) {
			handleTerminalConn(conn, ptyManager, params)
		})
		if err != nil {
			return fiber.NewError(fiber.StatusBadRequest, err.Error())
		}
		return nil
	})
}

func handleTerminalConn(conn *websocket.Conn, ptyManager *terminalsvc.PtyManager, params types.TerminalSpawnParams) {
	opened := time.Now()
	var connMu sync.Mutex
	connClosed := false

	// closeConn is the only closer: flag + close under one lock so a
	// concurrent PTY-callback write can never race the close (fasthttp
	// panics, rather than errors, on use-after-close). Writes are
	// serialized on the same mutex: the PTY pump and the exit path both
	// write while the read loop may be closing.
	closeConn := func() {
		connMu.Lock()
		if !connClosed {
			connClosed = true
			_ = conn.Close()
		}
		connMu.Unlock()
	}
	defer closeConn()
	// One panicking socket must never take down the daemon.
	defer func() {
		if r := recover(); r != nil {
			slog.Error("terminal socket panic", "panic", r)
		}
	}()

	sendClose := func(code int, reason string) {
		connMu.Lock()
		defer connMu.Unlock()
		if connClosed {
			return
		}
		_ = conn.WriteMessage(websocket.CloseMessage, websocket.FormatCloseMessage(code, reason))
		connClosed = true
		_ = conn.Close()
	}

	sendProto := func(msg proto.Message) {
		connMu.Lock()
		defer connMu.Unlock()
		if connClosed {
			return
		}
		data, err := protoMarshal.Marshal(msg)
		if err != nil {
			slog.Debug("terminal encode error", "error", err)
			connClosed = true
			return
		}
		if err := conn.WriteMessage(websocket.TextMessage, data); err != nil {
			slog.Debug("terminal send error", "error", err)
			connClosed = true
		}
	}
	sendError := func(text string) {
		sendProto(&consolev1.TerminalServerMessage{Event: &consolev1.TerminalServerMessage_Error{
			Error: &consolev1.TerminalError{Message: text},
		}})
	}
	sendBinary := func(chunk []byte) {
		bufPtr := terminalFramePool.Get().(*[]byte)
		buf := *bufPtr
		if cap(buf) < len(chunk)+1 {
			buf = make([]byte, len(chunk)+1)
		} else {
			buf = buf[:len(chunk)+1]
		}
		buf[0] = terminalOutputFrameTag
		copy(buf[1:], chunk)
		connMu.Lock()
		if !connClosed {
			if err := conn.WriteMessage(websocket.BinaryMessage, buf); err != nil {
				slog.Debug("terminal binary send error", "error", err)
				connClosed = true
			}
		}
		connMu.Unlock()
		const maxPooledFrameBytes = 64*1024 + 1
		if cap(buf) <= maxPooledFrameBytes {
			*bufPtr = buf[:0]
			terminalFramePool.Put(bufPtr)
		}
	}

	var session *terminalsvc.PtySession
	if params.SessionID != "" {
		// Reattach after a dropped socket; the shell outlives it for a grace period.
		session = ptyManager.Get(params.SessionID)
		if session == nil {
			sendError("Terminal session expired.")
			sendClose(4001, "Session expired")
			return
		}
	} else {
		var err error
		session, err = ptyManager.Spawn(params)
		if err != nil {
			slog.Warn("terminal spawn failed", "error", err, "took", time.Since(opened).Round(time.Millisecond).String())
			sendError(err.Error())
			sendClose(4000, "Spawn failed")
			return
		}
		// The shell itself starts in milliseconds; a slower spawn is the server
		// being slow to start it, not the shell.
		if took := time.Since(opened); took >= slowTerminalSpawn {
			slog.Warn("terminal spawn was slow", "took", took.Round(time.Millisecond).String(), "shell", session.Shell)
		}
	}

	// JSON compat: stream-decode PTY bytes to text so multibyte sequences
	// split across coalesced frames survive (mirrors Bun's TextDecoder
	// stream mode). Binary clients skip decoding entirely.
	// Backpressure: WS writes are synchronous, so a slow client throttles
	// flushes directly; the session queue itself is bounded at 8MB with
	// oldest-drop.
	decoder := terminalsvc.NewUTF8Decoder()
	sendOutput := func(text string) {
		if text == "" {
			return
		}
		sendProto(&consolev1.TerminalServerMessage{Event: &consolev1.TerminalServerMessage_Output{
			Output: &consolev1.TerminalOutput{Data: text},
		}})
	}
	flushDecoder := func() {
		if !params.Binary {
			sendOutput(decoder.Flush())
		}
	}

	var exitOnce sync.Once
	sendExit := func(code int) {
		exitOnce.Do(func() {
			code32 := int32(code)
			sendProto(&consolev1.TerminalServerMessage{Event: &consolev1.TerminalServerMessage_Exit{
				Exit: &consolev1.TerminalExit{Code: &code32},
			}})
		})
	}

	var attachGen uint64
	// Spawned goes out before any held output is replayed. On reattach the
	// session holds the real values; the new request's query may be empty.
	cols, rows := session.Size()
	sendProto(&consolev1.TerminalServerMessage{Event: &consolev1.TerminalServerMessage_Spawned{
		Spawned: &consolev1.TerminalSpawned{
			Id: session.ID, Pid: int32(session.Pid()), Cwd: session.Cwd, Shell: session.Shell,
			Cols: cols, Rows: rows,
		},
	}})
	attached := time.Now()
	var firstOutput sync.Once
	gen, ok := session.Attach(func(chunk []byte) {
		firstOutput.Do(func() {
			if took := time.Since(attached); took >= slowTerminalFirstOutput {
				slog.Warn("terminal shell was slow to print its first output", "took", took.Round(time.Millisecond).String(), "shell", session.Shell)
			}
		})
		if params.Binary {
			sendBinary(chunk)
		} else {
			sendOutput(decoder.Decode(chunk))
		}
	}, sendExit)
	if !ok {
		sendError("Terminal session expired.")
		sendClose(4001, "Session expired")
		return
	}
	attachGen = gen
	defer func() { session.Detach(attachGen) }()

	for {
		msgType, data, err := conn.ReadMessage()
		if err != nil {
			slog.Debug("terminal socket closed", "session", session.ID, "error", err)
			flushDecoder()
			connMu.Lock()
			connClosed = true
			connMu.Unlock()
			return
		}
		if len(data) > maxTerminalFrameBytes {
			sendError("Frame too large.")
			continue
		}
		switch msgType {
		case websocket.BinaryMessage:
			if !params.Binary {
				sendError("Binary frames require ?proto=binary.")
				continue
			}
			if len(data) == 0 {
				continue
			}
			if data[0] == terminalInputFrameTag {
				payload := data[1:]
				if len(payload) > maxTerminalInputBytes {
					sendError("Input too large.")
					continue
				}
				_ = session.Write(payload)
			} else {
				sendError(fmt.Sprintf("Unknown binary frame tag: %d", data[0]))
			}
		case websocket.TextMessage:
			// The type discriminator is read with encoding/json first so
			// unknown frame types still report their name; the payload
			// itself decodes as the canonical oneof.
			var kind struct {
				Type string `json:"type"`
			}
			var frame consolev1.TerminalClientMessage
			if err := json.Unmarshal(data, &kind); err != nil ||
				protoUnmarshal.Unmarshal(data, &frame) != nil {
				sendError("Invalid terminal frame: expected JSON.")
				continue
			}
			switch e := frame.GetEvent().(type) {
			case *consolev1.TerminalClientMessage_Input:
				if len(e.Input.GetData()) > maxTerminalInputBytes {
					sendError("Input too large.")
					continue
				}
				_ = session.Write([]byte(e.Input.GetData()))
			case *consolev1.TerminalClientMessage_Resize:
				if err := session.Resize(int(e.Resize.GetCols()), int(e.Resize.GetRows())); err != nil {
					sendError("Resize failed: " + err.Error())
				}
			case *consolev1.TerminalClientMessage_Kill:
				flushDecoder()
				sendExit(0)
				sendClose(websocket.CloseNormalClosure, "")
				ptyManager.Kill(session.ID)
				return
			default:
				sendError("Unknown terminal frame type: " + kind.Type)
			}
		}
	}
}

func parseSpawnParams(cwd, shell, label, cols, rows, proto string) (types.TerminalSpawnParams, error) {
	if proto != "" && proto != "binary" {
		return types.TerminalSpawnParams{}, fmt.Errorf("Unsupported proto: %s", proto)
	}
	return services.ResolveTerminalSpawnParams(
		cwd, shell, label,
		parseIntDefault(cols, 80), parseIntDefault(rows, 24),
		proto == "binary",
	)
}

func parseIntDefault(v string, fallback int) int {
	if v == "" {
		return fallback
	}
	n, err := strconv.Atoi(v)
	if err != nil || n <= 0 {
		return fallback
	}
	return n
}
