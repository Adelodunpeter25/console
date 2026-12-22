package tests

import (
	"io"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v3"
	"time"
)

// githubSecret stands in for a real PAT in leak assertions: it must never
// appear in a response body.
const githubSecret = "ghp_super_secret_value"

// toJSON re-serializes a decoded body for substring leak assertions.
func toJSON(v any) string { b, _ := json.Marshal(v); return string(b) }

// do sends a request through a Fiber app and returns status + decoded body.
func do(t *testing.T, app *fiber.App, method, path, body string) (int, map[string]any) {
	t.Helper()
	req := httptest.NewRequest(method, path, strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	resp, err := app.Test(req, fiber.TestConfig{Timeout: 10000 * time.Millisecond})
	if err != nil {
		t.Fatal(err)
	}
	raw, _ := io.ReadAll(resp.Body)
	var out map[string]any
	_ = json.Unmarshal(raw, &out)
	return resp.StatusCode, out
}
