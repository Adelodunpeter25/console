package browser

import (
	"context"
	"fmt"
	"net/http"
	"os"
	"testing"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

func TestScratchPerf(t *testing.T) {
	go http.ListenAndServe("127.0.0.1:5320", http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		fmt.Fprint(w, "<body style='margin:0'><div id=b style='width:100px;height:100px;background:red;position:absolute'></div><script>let x=0;function f(){x=(x+7)%1100;b.style.left=x+'px';b.style.top=(x/3)+'px';requestAnimationFrame(f)}f()</script>")
	}))
	dir, _ := os.MkdirTemp("", "s-")
	defer os.RemoveAll(dir)
	m := NewManagerWithDir(dir)
	defer m.Close()
	agent := m.HandlerFor("s")
	if _, err := agent(context.Background(), tools.BrowserActionRequest{Action: "navigate", URL: "http://127.0.0.1:5320/"}); err != nil {
		t.Fatal(err)
	}
	for _, width := range []int{0, 640} {
		frames, release, err := m.SubscribeTabStream(context.Background(), "s", "", width)
		if err != nil {
			t.Fatal(err)
		}
		n, bytes := 0, 0
		end := time.After(4 * time.Second)
	loop:
		for {
			select {
			case f := <-frames:
				n++
				bytes += len(f.Data)
			case <-end:
				break loop
			}
		}
		fmt.Printf("width=%d: %.1f fps, %d KB/frame, %.0f KB/s\n", width, float64(n)/4, bytes/max(n, 1)/1024, float64(bytes)/4/1024)
		release()
	}
	frames, release, _ := m.SubscribeTabStream(context.Background(), "s", "", 0)
	defer release()
	m.TakeControl("s", "me")
	time.Sleep(time.Second)
	start := time.Now()
	for i := 0; i < 200; i++ {
		m.SendInput("s", "", "me", Input{Type: "mouse", Kind: "move", X: float64(i%100) / 100, Y: 0.5})
	}
	fmt.Printf("200 mouse moves: %s (%.1f ms each)\n", time.Since(start).Round(time.Millisecond), float64(time.Since(start).Milliseconds())/200)
	_ = frames
}
