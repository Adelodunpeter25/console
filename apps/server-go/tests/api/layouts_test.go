package tests

import (
	"io"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v2"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/routes"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/layout"
)

type layoutEnvelope struct {
	Success bool `json:"success"`
	Data    struct {
		Layout *struct {
			SessionID  string `json:"sessionId"`
			Version    int    `json:"version"`
			LayoutJSON string `json:"layoutJson"`
			UpdatedAt  int64  `json:"updatedAt"`
		} `json:"layout"`
	} `json:"data"`
}

func layoutApp(t *testing.T) *fiber.App {
	t.Helper()
	manager, err := db.Open(db.OpenOptions{Path: ":memory:"})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(manager.Close)
	app := fiber.New()
	routes.RegisterLayoutRoutes(app, layout.NewService(manager))
	return app
}

func TestSessionLayoutGetPut(t *testing.T) {
	app := layoutApp(t)

	req := httptest.NewRequest("GET", "/api/sessions/s1/layout", nil)
	resp, err := app.Test(req, 10000)
	if err != nil {
		t.Fatal(err)
	}
	raw, _ := io.ReadAll(resp.Body)
	var env layoutEnvelope
	if err := json.Unmarshal(raw, &env); err != nil || !env.Success {
		t.Fatalf("get empty envelope: %s", raw)
	}
	if env.Data.Layout != nil {
		t.Fatalf("expected nil layout, got %+v", env.Data.Layout)
	}

	putBody := `{"version":1,"layoutJson":"{\"id\":\"s1\",\"root\":{\"type\":\"leaf\"}}"}`
	putReq := httptest.NewRequest("PUT", "/api/sessions/s1/layout", strings.NewReader(putBody))
	putReq.Header.Set("Content-Type", "application/json")
	putResp, err := app.Test(putReq, 10000)
	if err != nil {
		t.Fatal(err)
	}
	putRaw, _ := io.ReadAll(putResp.Body)
	var putEnv layoutEnvelope
	if err := json.Unmarshal(putRaw, &putEnv); err != nil || !putEnv.Success || putEnv.Data.Layout == nil {
		t.Fatalf("put envelope: %s", putRaw)
	}
	if putEnv.Data.Layout.SessionID != "s1" || putEnv.Data.Layout.Version != 1 {
		t.Fatalf("unexpected layout: %+v", putEnv.Data.Layout)
	}

	getReq := httptest.NewRequest("GET", "/api/sessions/s1/layout", nil)
	getResp, err := app.Test(getReq, 10000)
	if err != nil {
		t.Fatal(err)
	}
	getRaw, _ := io.ReadAll(getResp.Body)
	var getEnv layoutEnvelope
	if err := json.Unmarshal(getRaw, &getEnv); err != nil || !getEnv.Success || getEnv.Data.Layout == nil {
		t.Fatalf("get envelope: %s", getRaw)
	}
	if getEnv.Data.Layout.LayoutJSON != `{"id":"s1","root":{"type":"leaf"}}` {
		t.Fatalf("unexpected layoutJson: %s", getEnv.Data.Layout.LayoutJSON)
	}

	badReq := httptest.NewRequest("PUT", "/api/sessions/s1/layout", strings.NewReader(`{"version":1,"layoutJson":"not-json"}`))
	badReq.Header.Set("Content-Type", "application/json")
	badResp, err := app.Test(badReq, 10000)
	if err != nil {
		t.Fatal(err)
	}
	if badResp.StatusCode == 200 {
		t.Fatalf("expected non-200 for invalid JSON, got %d", badResp.StatusCode)
	}

	oversized := strings.Repeat("a", 256*1024+1)
	bigBody := `{"version":1,"layoutJson":"` + oversized + `"}`
	bigReq := httptest.NewRequest("PUT", "/api/sessions/s1/layout", strings.NewReader(bigBody))
	bigReq.Header.Set("Content-Type", "application/json")
	bigResp, err := app.Test(bigReq, 10000)
	if err != nil {
		t.Fatal(err)
	}
	if bigResp.StatusCode == 200 {
		t.Fatalf("expected non-200 for oversized layout, got %d", bigResp.StatusCode)
	}
}
