// Batched GETs: one round trip for the reads a client needs at startup.
package routes

import (
	"bytes"
	"encoding/json"
	"strings"
	"sync"

	"github.com/gofiber/fiber/v3"
	"github.com/valyala/fasthttp"
)

const (
	maxBatchRequests = 32
	batchConcurrency = 8
)

type batchRequest struct {
	Path string `json:"path"`
}

type batchResponse struct {
	Status int             `json:"status"`
	Body   json.RawMessage `json:"body"`
}

var batchNull = json.RawMessage("null")

// RegisterBatchRoutes must run after the auth gate: the batch itself is
// authenticated, and each inner request passes through the same gate again
// with the caller's headers.
func RegisterBatchRoutes(app *fiber.App) {
	app.Post("/api/batch", func(c fiber.Ctx) error {
		var body struct {
			Requests []batchRequest `json:"requests"`
		}
		if err := json.Unmarshal(c.Body(), &body); err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Invalid request body."})
		}
		if len(body.Requests) > maxBatchRequests {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Too many requests in batch."})
		}
		// Read on every call: the server handler is installed once Listen runs,
		// after routes are registered.
		handler := app.Server().Handler
		outer := c.RequestCtx()
		responses := make([]batchResponse, len(body.Requests))
		sem := make(chan struct{}, batchConcurrency)
		var wg sync.WaitGroup
		for i, req := range body.Requests {
			if !batchablePath(req.Path) || handler == nil {
				responses[i] = batchResponse{Status: fiber.StatusBadRequest, Body: batchNull}
				continue
			}
			inner := batchInnerRequest(outer, req.Path)
			wg.Add(1)
			sem <- struct{}{}
			go func(i int) {
				defer func() { <-sem; wg.Done() }()
				responses[i] = runBatchRequest(handler, outer, inner)
			}(i)
		}
		wg.Wait()
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"responses": responses}})
	})
}

func batchablePath(path string) bool {
	p, _, _ := strings.Cut(path, "?")
	if !strings.HasPrefix(p, "/api/") || strings.HasPrefix(p, "/api/batch") || strings.Contains(p, "..") {
		return false
	}
	return !(p == "/api/events" || strings.Contains(p, "/stream") || strings.Contains(p, "/events") ||
		strings.HasSuffix(p, "/watch") || strings.HasSuffix(p, "/player"))
}

// batchInnerRequest copies the caller's headers so auth and device origin
// behave exactly as for a direct request. Built before the goroutines start:
// the outer header is not safe to read concurrently.
func batchInnerRequest(outer *fasthttp.RequestCtx, path string) *fasthttp.Request {
	req := &fasthttp.Request{}
	outer.Request.Header.CopyTo(&req.Header)
	req.Header.SetMethod(fiber.MethodGet)
	req.Header.SetRequestURI(path)
	req.Header.SetContentLength(0)
	req.Header.Del(fiber.HeaderContentType)
	// Compression is applied once, to the outer reply.
	req.Header.Del(fiber.HeaderAcceptEncoding)
	return req
}

func runBatchRequest(handler fasthttp.RequestHandler, outer *fasthttp.RequestCtx, req *fasthttp.Request) batchResponse {
	var ctx fasthttp.RequestCtx
	ctx.Init(req, outer.RemoteAddr(), nil)
	handler(&ctx)
	resp := &ctx.Response
	// Reading a stream body would block until the stream ends; resetting
	// closes it so the handler's writer exits.
	if bytes.HasPrefix(resp.Header.ContentType(), []byte("text/event-stream")) {
		resp.ResetBody()
		return batchResponse{Status: fiber.StatusBadRequest, Body: batchNull}
	}
	if resp.IsBodyStream() {
		resp.ResetBody()
		return batchResponse{Status: resp.StatusCode(), Body: batchNull}
	}
	out := batchResponse{Status: resp.StatusCode(), Body: batchNull}
	if raw := resp.Body(); len(resp.Header.ContentEncoding()) == 0 && json.Valid(raw) {
		out.Body = append(json.RawMessage(nil), raw...)
	}
	return out
}
