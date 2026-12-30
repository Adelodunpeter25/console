// Spike routes for provider-neutral remote sandboxes. POST /api/sandbox-bridges
// provisions a sandbox with a provider, installs console bridge via installed
// binary, and exposes its port. GET /api/sandbox-bridge/:id/* reverse-proxies
// HTTP and WebSocket traffic to that bridge, so desktop and mobile clients
// keep speaking their existing protocols.
package routes

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/url"
	"os"
	"strings"
	"sync"
	"time"

	"github.com/fasthttp/websocket"
	"github.com/gofiber/fiber/v3"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/sandbox"
)

type sandboxBridgeBody struct {
	Provider          string `json:"provider"`
	Source            string `json:"source"`
	GitHubURL         string `json:"githubUrl"`
	CloneDepth        int    `json:"cloneDepth"`
	TTL               int    `json:"ttl"`
	MachineType       string `json:"machineType"`
	BinaryPath        string `json:"binaryPath"`
	InstallScriptPath string `json:"installScriptPath"`
}

func randomBridgeToken() (string, error) {
	b := make([]byte, 16)
	if _, err := rand.Read(b); err != nil {
		return "", err
	}
	return hex.EncodeToString(b), nil
}

func RegisterSandboxBridgeRoutes(app *fiber.App) {
	if os.Getenv("BOAT_API_KEY") != "" {
		if p, err := sandbox.NewBoat(os.Getenv("BOAT_API_KEY"), os.Getenv("BOAT_API_BASE")); err == nil {
			sandbox.Register(p)
		}
	}
	app.Get("/api/sandbox-providers", func(c fiber.Ctx) error {
		return c.JSON(fiber.Map{"success": true, "data": sandbox.List()})
	})

	app.Post("/api/sandbox-bridges", func(c fiber.Ctx) error {
		var body sandboxBridgeBody
		if err := json.Unmarshal(c.Body(), &body); err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Invalid request body."})
		}
		provider, err := sandbox.Get(body.Provider)
		if err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		token, err := randomBridgeToken()
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		inst, err := provider.Create(c.Context(), sandbox.CreateSpec{
			SessionID:         "bridge-" + token[:8],
			Source:            body.Source,
			GitHubURL:         body.GitHubURL,
			CloneDepth:        body.CloneDepth,
			TTL:               body.TTL,
			MachineType:       body.MachineType,
			BridgeToken:       token,
			BinaryPath:        body.BinaryPath,
			InstallScriptPath: body.InstallScriptPath,
		})
		if err != nil {
			return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		// Wait for the in-VM bridge before exposing a public URL: publishing
		// early issues an auth cookie for a stale route generation.
		if err := provider.Ready(c.Context(), inst.ID, sandbox.BridgePort); err != nil {
			_ = provider.Delete(context.Background(), inst.ID)
			return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		endpoint, err := provider.Expose(c.Context(), inst.ID, sandbox.BridgePort)
		if err != nil {
			_ = provider.Delete(context.Background(), inst.ID)
			return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		endpoint.Token = token
		sandbox.Save(*inst, endpoint)
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{
			"id": inst.ID, "provider": inst.Provider, "cwd": inst.Cwd, "state": inst.State,
		}})
	})

	app.Delete("/api/sandbox-bridges/:id", func(c fiber.Ctx) error {
		id := c.Params("id")
		inst, _, ok := sandbox.Lookup(id)
		if !ok {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "unknown sandbox bridge"})
		}
		provider, err := sandbox.Get(inst.Provider)
		if err != nil {
			return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		if c.Query("action") == "stop" {
			err = provider.Stop(c.Context(), id)
		} else {
			err = provider.Delete(c.Context(), id)
		}
		if err != nil {
			return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		sandbox.Remove(id)
		return c.JSON(fiber.Map{"success": true, "deleted": true})
	})

	app.All("/api/sandbox-bridge/:id/*", func(c fiber.Ctx) error {
		_, endpoint, ok := sandbox.Lookup(c.Params("id"))
		if !ok {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"error": "unknown sandbox bridge"})
		}
		target, err := bridgeTarget(endpoint.URL, c.Params("*"), c)
		if err != nil {
			return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"error": err.Error()})
		}
		if strings.EqualFold(c.Get("Upgrade"), "websocket") {
			return proxyBridgeWebSocket(c, target, endpoint)
		}
		return proxyBridgeHTTP(c, target, endpoint)
	})
}

func bridgeTarget(base, path string, c fiber.Ctx) (string, error) {
	u, err := url.Parse(base)
	if err != nil {
		return "", err
	}
	u.Path = strings.TrimRight(u.Path, "/") + "/" + strings.TrimLeft(path, "/")
	q := u.Query()
	c.RequestCtx().QueryArgs().VisitAll(func(k, v []byte) {
		if string(k) != "token" {
			q.Add(string(k), string(v))
		}
	})
	u.RawQuery = q.Encode()
	return u.String(), nil
}

func setEndpointHeaders(h http.Header, endpoint sandbox.Endpoint) {
	if endpoint.AccessCookie != "" {
		h.Set("Cookie", "_port_auth="+endpoint.AccessCookie)
	}
	if endpoint.Token != "" {
		h.Set("Authorization", "Bearer "+endpoint.Token)
	}
}

func proxyBridgeHTTP(c fiber.Ctx, target string, endpoint sandbox.Endpoint) error {
	req, err := http.NewRequestWithContext(c.Context(), c.Method(), target, strings.NewReader(string(c.Body())))
	if err != nil {
		return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"error": err.Error()})
	}
	c.Request().Header.VisitAll(func(k, v []byte) {
		if strings.EqualFold(string(k), "Host") || strings.EqualFold(string(k), "Authorization") || strings.EqualFold(string(k), "Cookie") {
			return
		}
		req.Header.Add(string(k), string(v))
	})
	setEndpointHeaders(req.Header, endpoint)
	resp, err := (&http.Client{Timeout: 30 * time.Second}).Do(req)
	if err != nil {
		return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"error": err.Error()})
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(resp.Body)
	if err != nil {
		return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"error": err.Error()})
	}
	for k, v := range resp.Header {
		if strings.EqualFold(k, "Content-Length") || strings.EqualFold(k, "Transfer-Encoding") {
			continue
		}
		c.Set(k, strings.Join(v, ", "))
	}
	return c.Status(resp.StatusCode).Send(body)
}

var bridgeDialer = websocket.Dialer{HandshakeTimeout: 10 * time.Second}

func proxyBridgeWebSocket(c fiber.Ctx, target string, endpoint sandbox.Endpoint) error {
	headers := http.Header{}
	setEndpointHeaders(headers, endpoint)
	remote, resp, err := bridgeDialer.Dial(wsURL(target), headers)
	if err != nil {
		detail := err.Error()
		if resp != nil {
			body, _ := io.ReadAll(io.LimitReader(resp.Body, 512))
			_ = resp.Body.Close()
			detail = fmt.Sprintf("upstream %d: %s", resp.StatusCode, strings.TrimSpace(string(body)))
		}
		slog.Warn("sandbox bridge upstream websocket failed", "detail", detail)
		return c.Status(fiber.StatusBadGateway).JSON(fiber.Map{"error": detail})
	}
	err = upgrader.Upgrade(c.RequestCtx(), func(client *websocket.Conn) {
		var closeOnce sync.Once
		shutdown := func() {
			closeOnce.Do(func() {
				_ = client.Close()
				_ = remote.Close()
			})
		}
		defer shutdown()
		done := make(chan struct{}, 2)
		go pipeWS(client, remote, done)
		go pipeWS(remote, client, done)
		<-done
		shutdown()
	})
	// fasthttp runs the Upgrade handler after hijack, so remote must stay open
	// until that handler closes it.
	if err != nil {
		_ = remote.Close()
	}
	return err
}

func wsURL(raw string) string {
	if strings.HasPrefix(raw, "https://") {
		return "wss://" + strings.TrimPrefix(raw, "https://")
	}
	return "ws://" + strings.TrimPrefix(raw, "http://")
}

func pipeWS(dst, src *websocket.Conn, done chan<- struct{}) {
	defer func() { done <- struct{}{} }()
	for {
		kind, data, err := src.ReadMessage()
		if err != nil {
			return
		}
		if err := dst.WriteMessage(kind, data); err != nil {
			return
		}
		if kind == websocket.CloseMessage {
			return
		}
	}
}
