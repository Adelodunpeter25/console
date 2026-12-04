package browser_test

import (
	"context"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/MoeForge/moego/json"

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
<body style="height: 2400px;">
  <h1>Welcome</h1>
  <form onsubmit="event.preventDefault(); document.getElementById('form-out').textContent = 'Submitted: ' + document.getElementById('name-input').value;">
    <input id="name-input" type="text" placeholder="Your name" aria-label="Your name" />
    <button id="greet-btn" type="button" onclick="document.getElementById('greeting').textContent = 'Hello, ' + document.getElementById('name-input').value">Greet</button>
  </form>
  <div id="greeting"></div>
  <div id="form-out"></div>
  <a id="next-link" href="/items?page=1">View Items</a>
  <button id="async-btn" onclick="setTimeout(() => { const d = document.createElement('div'); d.id = 'async-done'; d.textContent = 'Loaded!'; document.body.appendChild(d); }, 120)">Load Async</button>
</body>
</html>`))
	})
	mux.HandleFunc("/items", func(w http.ResponseWriter, r *http.Request) {
		page := r.URL.Query().Get("page")
		if page == "" {
			page = "1"
		}
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		if page == "1" {
			_, _ = w.Write([]byte(`<!doctype html>
<html>
<head><title>Items Page 1</title></head>
<body>
  <h1>Items</h1>
  <ul id="list">
    <li class="item"><a class="name" href="/item/1">Alpha</a><span class="price">$10</span></li>
    <li class="item"><a class="name" href="/item/2">Beta</a><span class="price">$20</span></li>
  </ul>
  <a id="next-page" href="/items?page=2">Next Page</a>
</body>
</html>`))
			return
		}
		_, _ = w.Write([]byte(`<!doctype html>
<html>
<head><title>Items Page 2</title></head>
<body>
  <h1>Items</h1>
  <ul id="list">
    <li class="item"><a class="name" href="/item/3">Gamma</a><span class="price">$30</span></li>
  </ul>
</body>
</html>`))
	})
	return httptest.NewServer(mux)
}

func TestServerBrowserActionsAndBrowserUse(t *testing.T) {
	srv := newTestSite()
	defer srv.Close()

	mgr := browser.NewManagerWithDir(t.TempDir())
	defer mgr.Close()

	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()

	handler := mgr.HandlerFor("sess-1")

	// 1. Navigate
	navRes, err := handler(ctx, tools.BrowserActionRequest{
		Action: "navigate",
		URL:    srv.URL,
		NewTab: true,
	})
	if err != nil || navRes.Error != "" {
		t.Fatalf("navigate failed: err=%v resErr=%s", err, navRes.Error)
	}
	if !strings.Contains(navRes.Result, "Title: Test Home") {
		t.Fatalf("unexpected navigate result: %s", navRes.Result)
	}

	// 2. Snapshot + ref-based type (with submit) + ref-based click
	snapRes, err := handler(ctx, tools.BrowserActionRequest{Action: "snapshot"})
	if err != nil || snapRes.Error != "" {
		t.Fatalf("snapshot failed: err=%v resErr=%s", err, snapRes.Error)
	}
	inputRef := findRefInSnapshot(snapRes.Result, "textbox")
	greetRef := findRefInSnapshot(snapRes.Result, `button "Greet"`)
	if inputRef == "" || greetRef == "" {
		t.Fatalf("could not find refs in snapshot:\n%s", snapRes.Result)
	}

	if res, err := handler(ctx, tools.BrowserActionRequest{
		Action: "type",
		Ref:    inputRef,
		Text:   "Alice",
		Submit: true,
	}); err != nil || res.Error != "" {
		t.Fatalf("ref type failed: err=%v resErr=%s", err, res.Error)
	}
	clickRes, err := handler(ctx, tools.BrowserActionRequest{
		Action: "click",
		Ref:    greetRef,
	})
	if err != nil || clickRes.Error != "" {
		t.Fatalf("ref click failed: err=%v resErr=%s", err, clickRes.Error)
	}


	// 3. get_content + query + run_js
	contentRes, err := handler(ctx, tools.BrowserActionRequest{Action: "get_content"})
	if err != nil || contentRes.Error != "" || !strings.Contains(contentRes.Result, "Hello, Alice") {
		t.Fatalf("get_content failed: err=%v resErr=%s result=%s", err, contentRes.Error, contentRes.Result)
	}
	jsRes, err := handler(ctx, tools.BrowserActionRequest{
		Action: "run_js",
		Script: "document.getElementById('form-out').textContent",
	})
	if err != nil || jsRes.Error != "" || !strings.Contains(jsRes.Result, "Submitted: Alice") {
		t.Fatalf("run_js failed: err=%v resErr=%s result=%s", err, jsRes.Error, jsRes.Result)
	}

	// 4. wait_for + screenshot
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

	// 5. browseruse kernel end-to-end: open, tabs, goto, find+handle, role/text locators, scroll, paginate, closeAll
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
		const home = await browser.open({ url: ` + jsonQuote(srv.URL) + ` });
		const tabs = await browser.tabs();
		const h = await browser.find({ role: "button", name: "Greet" });
		await browser.type({ selector: "#name-input", text: "Bob" });
		await browser.click({ handle: h.handle });
		const content = await browser.content({ selector: "#greeting" });
		const scrolled = await browser.scroll({ direction: "down", amount: 500 });
		await browser.goto({ url: ` + jsonQuote(srv.URL+"/items?page=1") + ` });
		const page1 = await browser.extract({
			scope: "#list",
			items: ".item",
			fields: { name: ".name", price: ".price" }
		});
		const paged = await browser.paginate({
			scope: "#list",
			itemSelector: ".item",
			next: { text: "Next Page" },
			maxPages: 3,
			extract: {
				name: ".name",
				href: { selector: ".name", attribute: "href" },
				price: ".price"
			}
		});
		const closed = await browser.closeAll();
		return { home, tabCount: tabs.length, content, scrollY: scrolled.scrollY, page1, paged, closed };
	`
	rawArgs, _ := json.Marshal(map[string]any{"code": script})
	out, err := browserTool.Execute(ctx, rawArgs)
	if err != nil {
		t.Fatalf("browseruse execute failed: %v", err)
	}
	outJSON, _ := json.Marshal(out)
	outStr := string(outJSON)
	for _, want := range []string{"Hello, Bob", "Alpha", "Beta", "Gamma", "$30"} {
		if !strings.Contains(outStr, want) {
			t.Fatalf("browseruse output missing %q:\n%s", want, outStr)
		}
	}

	// 6. htmlrender preview tool end-to-end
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

func findRefInSnapshot(snap, needle string) string {
	for _, line := range strings.Split(snap, "\n") {
		if !strings.Contains(line, needle) {
			continue
		}
		idx := strings.Index(line, "[ref=")
		if idx == -1 {
			continue
		}
		rest := line[idx+len("[ref="):]
		end := strings.Index(rest, "]")
		if end == -1 {
			continue
		}
		return rest[:end]
	}
	return ""
}

func TestSetCookiesAndPersistentProfile(t *testing.T) {
	srv := newTestSite()
	defer srv.Close()

	profileDir := t.TempDir()
	ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
	defer cancel()

	mgr1 := browser.NewManagerWithDir(profileDir)
	if err := mgr1.SetCookies(ctx, []browser.Cookie{
		{
			Domain:      "127.0.0.1",
			Path:        "/",
			Name:        "console_session",
			Value:       "secret-123",
			ExpiresAtMs: time.Now().Add(24 * time.Hour).UnixMilli(),
		},
	}); err != nil {
		mgr1.Close()
		t.Fatalf("SetCookies failed: %v", err)
	}

	h1 := mgr1.HandlerFor("sess-cookie-1")
	if res, err := h1(ctx, tools.BrowserActionRequest{Action: "navigate", URL: srv.URL, NewTab: true}); err != nil || res.Error != "" {
		mgr1.Close()
		t.Fatalf("navigate 1 failed: err=%v resErr=%s", err, res.Error)
	}
	js1, err := h1(ctx, tools.BrowserActionRequest{Action: "run_js", Script: "document.cookie"})
	if err != nil || js1.Error != "" || !strings.Contains(js1.Result, "console_session=secret-123") {
		mgr1.Close()
		t.Fatalf("cookie missing in first manager: err=%v resErr=%s result=%s", err, js1.Error, js1.Result)
	}
	mgr1.Close()

	// Reopen with the same profileDir and verify the cookie persisted on disk.
	mgr2 := browser.NewManagerWithDir(profileDir)
	defer mgr2.Close()
	h2 := mgr2.HandlerFor("sess-cookie-2")
	if res, err := h2(ctx, tools.BrowserActionRequest{Action: "navigate", URL: srv.URL, NewTab: true}); err != nil || res.Error != "" {
		t.Fatalf("navigate 2 failed: err=%v resErr=%s", err, res.Error)
	}
	js2, err := h2(ctx, tools.BrowserActionRequest{Action: "run_js", Script: "document.cookie"})
	if err != nil || js2.Error != "" || !strings.Contains(js2.Result, "console_session=secret-123") {
		t.Fatalf("cookie did not persist across restart: err=%v resErr=%s result=%s", err, js2.Error, js2.Result)
	}
}

func jsonQuote(s string) string {
	b, _ := json.Marshal(s)
	return string(b)
}
