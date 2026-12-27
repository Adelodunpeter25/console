package routes

import (
	"context"
	"fmt"
	"net"
	"net/http"
	"net/url"
	"os"
	"testing"
	"time"

	"github.com/fasthttp/websocket"
	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browser"
)

func TestScratchInputs(t *testing.T) {
	go http.ListenAndServe("127.0.0.1:5321", http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		fmt.Fprint(w, "<body style='margin:0'><div id=b style='position:absolute;left:0;top:0;width:1280px;height:600px;background:#eee'></div><button id=btn style='position:absolute;left:640px;top:700px;width:200px;height:60px' onclick=\"document.title='clicked'\">go</button><div style='height:5000px'></div><script>window.moves=0;window.maxx=0;document.onmousemove=e=>{moves++;maxx=Math.max(maxx,e.clientX)}</script>")
	}))
	dir, _ := os.MkdirTemp("", "s-")
	defer os.RemoveAll(dir)
	mgr := browser.NewManagerWithDir(dir)
	defer mgr.Close()
	app := fiber.New()
	RegisterBrowserRoutes(app, mgr)
	ln, _ := net.Listen("tcp", "127.0.0.1:5322")
	go app.Listener(ln)
	time.Sleep(300 * time.Millisecond)
	agent := mgr.HandlerFor("s")
	if _, err := agent(context.Background(), tools.BrowserActionRequest{Action: "navigate", URL: "http://127.0.0.1:5321/"}); err != nil {
		t.Fatal(err)
	}
	u := url.URL{Scheme: "ws", Host: "127.0.0.1:5322", Path: "/api/sessions/s/browser/ws", RawQuery: "viewer=v1"}
	c, _, err := websocket.DefaultDialer.Dial(u.String(), nil)
	if err != nil {
		t.Fatal(err)
	}
	go func() {
		for {
			if _, _, err := c.ReadMessage(); err != nil {
				return
			}
		}
	}()
	time.Sleep(time.Second)
	c.WriteJSON(map[string]any{"type": "take"})
	start := time.Now()
	for i := 0; i < 300; i++ {
		c.WriteJSON(map[string]any{"type": "mouse", "kind": "move", "x": float64(i) / 300, "y": 0.2})
	}
	for i := 0; i < 5; i++ {
		c.WriteJSON(map[string]any{"type": "wheel", "x": 0.5, "y": 0.2, "dx": 0, "dy": 100})
	}
	c.WriteJSON(map[string]any{"type": "mouse", "kind": "move", "x": 0.6, "y": 0.9})
	c.WriteJSON(map[string]any{"type": "mouse", "kind": "down", "x": 0.6, "y": 0.9, "clicks": 1})
	c.WriteJSON(map[string]any{"type": "mouse", "kind": "up", "x": 0.6, "y": 0.9, "clicks": 1})
	for i := 0; i < 100; i++ {
		time.Sleep(100 * time.Millisecond)
		r, _ := agentEval(mgr)
		if r.title == "clicked" {
			fmt.Printf("click landed after %s; mouse events the page saw: %s; scrolled: %s\n", time.Since(start).Round(time.Millisecond), r.moves, r.scroll)
			return
		}
	}
	t.Fatal("click never landed")
}

type evalOut struct{ title, moves, scroll string }

func agentEval(mgr *browser.Manager) (evalOut, error) {
	res := evalOut{}
	h := mgr.HandlerFor("s")
	r, err := h(context.Background(), tools.BrowserActionRequest{Action: "run_js", Script: "document.title+'|'+moves+'|'+Math.round(scrollY)"})
	if err != nil {
		return res, err
	}
	parts := splitBar(r.Result)
	if len(parts) == 3 {
		res = evalOut{parts[0], parts[1], parts[2]}
	}
	return res, nil
}

func splitBar(s string) []string {
	out, cur := []string{}, ""
	for _, ch := range s {
		if ch == '|' {
			out = append(out, cur)
			cur = ""
		} else {
			cur += string(ch)
		}
	}
	return append(out, cur)
}
