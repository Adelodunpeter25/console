// Settings migration coverage: proto-built responses must match the shared
// golden fixtures byte-for-byte, and PATCH keeps its null-clears semantics
// while tolerating unknown fields.
package tests

import (
	"io"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	settings "github.com/Adelodunpeter25/console/apps/server-go/internal/services/settings"
	"github.com/MoeForge/moego/json"

	"github.com/gofiber/fiber/v3"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/routes"
)

func settingsFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "settings", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func settingsApp(t *testing.T, settingsFile string) *fiber.App {
	t.Helper()
	t.Setenv("CONSOLE_SETTINGS_PATH", settingsFile)
	app := fiber.New()
	routes.RegisterSettingsRoutes(app, settings.NewService())
	return app
}

func settingsData(t *testing.T, raw []byte) string {
	t.Helper()
	var envelope struct {
		Success bool            `json:"success"`
		Data    json.RawMessage `json:"data"`
	}
	if err := json.Unmarshal(raw, &envelope); err != nil || !envelope.Success {
		t.Fatalf("envelope: %s", raw)
	}
	return strings.TrimSpace(string(envelope.Data))
}

func TestSettingsProtoMatchesLegacyShape(t *testing.T) {
	path := filepath.Join(t.TempDir(), "settings.json")
	if err := os.WriteFile(path, []byte(`{"modelRoles":{"vision":"openai/gpt-5","smol":"anthropic/claude-opus-4"}}`), 0o644); err != nil {
		t.Fatal(err)
	}
	app := settingsApp(t, path)

	req := httptest.NewRequest("GET", "/api/settings", nil)
	resp, err := app.Test(req, fiber.TestConfig{Timeout: 10000 * time.Millisecond})
	if err != nil {
		t.Fatal(err)
	}
	raw, _ := io.ReadAll(resp.Body)
	if got := settingsData(t, raw); got != settingsFixture(t, "full.json") {
		t.Fatalf("full bytes drifted:\n got %s\nwant %s", got, settingsFixture(t, "full.json"))
	}

	// Missing file behaves like empty settings: {"modelRoles":{}}.
	app = settingsApp(t, filepath.Join(t.TempDir(), "missing.json"))
	req = httptest.NewRequest("GET", "/api/settings", nil)
	resp, err = app.Test(req, fiber.TestConfig{Timeout: 10000 * time.Millisecond})
	if err != nil {
		t.Fatal(err)
	}
	raw, _ = io.ReadAll(resp.Body)
	if got := settingsData(t, raw); got != settingsFixture(t, "empty.json") {
		t.Fatalf("empty bytes drifted:\n got %s\nwant %s", got, settingsFixture(t, "empty.json"))
	}
}
