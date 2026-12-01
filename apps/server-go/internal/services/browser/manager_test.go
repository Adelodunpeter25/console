package browser_test

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browser"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browseruse"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/htmlrender"
)

func newTestSite() *httptest.Server {
	mux := http.NewServeMux()
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = w.Write([]byte(`<!doctype html>
<html>
<head><title>Test Home</title></head>
<body style="height: 2000px;">
  <h1>Welcome</h1>
  <input id="name-input" type="text" placeholder="Your name" />
  <button id="greet-btn" onclick="document.getElementById('greeting').textContent = 'Hello, ' + document.getElementById('name-input').value">Greet</button>
  <div id="greeting"></div>
  <a id="next-link" href="/items">View Items</a>
  <button id="async-btn" onclick="setTimeout(() => { const d = document.createElement('div'); d.id = 'async-done'; d.textContent = 'Loaded!'; document.body.appendChild(d); }, 150)">Load Async</button>
</body>
</html>`))
	})
	mux.HandleFunc("/items", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = w.Write([]byte(`<!doctype html>
<html>
<head><title>Items Page</title></head>
<body>
  <h1>Items</h1>
  <ul id="list">
    <li class="item"><span class="name">Alpha</span><span class="price">$10</span></li>
    <li class="item"><span class="name">Beta</span><span class="price">$20</span></li>
  </ul>
</body>
</html>`))
	})
	return httptest.NewServer(mux)
}

func TestServerBrowserActionsAndBrowserUse(t *testing.T) {
	srv := newTestSite()
	defer srv.Close()

	mgr := browser.NewManager()
	defer mgr.Close()

	ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
	defer cancel()

	handler := mgr.HandlerFor("sess-1")

	// 1. Navigate
	navRes, err := handler(ctx, tools.BrowserActionRequest{
		Action: "navigate",
		URL:    srv.URL,
		NewTab: true,
	})
	if err != nil {
		t.Fatalf("navigate err: %v", err)
	}
	if navRes.Error != "" {
		t.Fatalf("navigate error: %s", navRes.Error)
	}
	if !strings.Contains(navRes.Result, "Title: Test Home") {
		t.Fatalf("unexpected navigate result: %s", navRes.Result)
	}

	// 2. Type + Click + WaitFor + Screenshot
	if res, err := handler(ctx, tools.BrowserActionRequest{
		Action:   "type",
		Selector: "#name-input",
		Text:     "Alice",
	}); err != nil || res.Error != "" {
		t.Fatalf("type failed: err=%v resErr=%s", err, res.Error)
	}
	if res, err := handler(ctx, tools.BrowserActionRequest{
		Action:   "click",
		Selector: "#greet-btn",
	}); err != nil || res.Error != "" {
		t.Fatalf("click failed: err=%v resErr=%s", err, res.Error)
	}
	if res, err := handler(ctx, tools.BrowserActionRequest{
		Action:   "query",
		Selector: "#greeting",
	}); err != nil || res.Error != "" || !strings.Contains(res.Result, "Hello, Alice") {
		t.Fatalf("query failed: err=%v resErr=%s result=%s", err, res.Error, res.Result)
	}

	if res, err := handler(ctx, tools.BrowserActionRequest{
		Action:   "click",
		Selector: "#async-btn",
	}); err != nil || res.Error != "" {
		t.Fatalf("async click failed: err=%v resErr=%s", err, res.Error)
	}
	if res, err := handler(ctx, tools.BrowserActionRequest{
		Action:    "wait_for",
		Selector:  "#async-done",
		Text:      "Loaded!",
		TimeoutMs: 5000,
	}); err != nil || res.Error != "" {
		t.Fatalf("wait_for failed: err=%v resErr=%s", err, res.Error)
	}

	shotRes, err := handler(ctx, tools.BrowserActionRequest{Action: "screenshot"})
	if err != nil || shotRes.Error != "" || shotRes.ImageBase64 == "" {
		t.Fatalf("screenshot failed: err=%v resErr=%s b64len=%d", err, shotRes.Error, len(shotRes.ImageBase64))
	}

	// 3. browseruse kernel end-to-end
	buMgr := browseruse.NewManager()
	defer buMgr.DropSession("sess-bu")

	reg := tools.NewRegistry()
	if _, err := browseruse.NewLoader(buMgr, "sess-bu", mgr.HandlerFor("sess-bu")).Load(reg); err != nil {
		t.Fatalf("load browseruse: %v", err)
	}
	browserTool, err := reg.Get("browser")
	if err != nil {
		t.Fatalf("browser tool not registered: %v", err)
	}

	script := `
		const opened = await browser.open({ url: ` + jsonQuote(srv.URL+"/items") + ` });
		const snap = await browser.snapshot();
		const extracted = await browser.extract({
			scope: "#list",
			items: ".item",
			fields: { name: ".name", price: ".price" }
		});
		const closed = await browser.closeAll();
		return { opened, hasSnap: snap.includes("Items"), extracted, closed };
	`
	rawArgs, _ := json.Marshal(map[string]any{"code": script})
	out, err := browserTool.Execute(ctx, rawArgs)
	if err != nil {
		t.Fatalf("browseruse execute failed: %v", err)
	}
	outJSON, _ := json.Marshal(out)
	outStr := string(outJSON)
	if !strings.Contains(outStr, "Alpha") || !strings.Contains(outStr, "$20") {
		t.Fatalf("unexpected browseruse output: %s", outStr)
	}

	// 4. htmlrender preview tool end-to-end
	previewTool := htmlrender.NewPreviewTool(htmlrender.Options{}, mgr.HandlerFor("sess-preview"))
	previewArgs, _ := json.Marshal(map[string]any{
		"html": "<!doctype html><html><head><title>Preview Test</title></head><body><h1>Hi</h1></body></html>",
	})
	previewOut, err := previewTool.Execute(ctx, previewArgs)
	if err != nil {
		t.Fatalf("preview execute failed: %v", err)
	}
	previewJSON, _ := json.Marshal(previewOut)
	if !strings.Contains(string(previewJSON), "Preview captured") || !strings.Contains(string(previewJSON), "image/png") {
		t.Fatalf("unexpected preview output: %s", string(previewJSON))
	}

	mgr.DropSession("sess-1")
	mgr.DropSession("sess-bu")
	mgr.DropSession("sess-preview")
}

func jsonQuote(s string) string {
	b, _ := json.Marshal(s)
	return string(b)
}
