// The commit log stream is what removes the manual refresh from the picker:
// a commit made outside any request must arrive on its own.
package tests

import (
	"bufio"
	"context"
	"net"
	"net/http"
	"net/url"
	"strings"
	"testing"
	"time"

	"github.com/gofiber/fiber/v2"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/routes"
	fssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
)

// startGitLogWatch opens the SSE route and returns a channel of data frames.
func startGitLogWatch(t *testing.T, repo string) <-chan string {
	t.Helper()
	watch, err := fssvc.NewFsWatchService()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(watch.Close)
	app := fiber.New()
	routes.RegisterGitRoutes(app, gitsvc.NewGitService(), watch)

	// A real listener, not app.Test: an SSE body never ends, so app.Test would
	// block reading it to completion.
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = ln.Close() })
	go func() { _ = app.Listener(ln) }()

	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	target := "http://" + ln.Addr().String() + "/api/git/log/watch?path=" + url.QueryEscape(repo)
	req, err := http.NewRequestWithContext(ctx, "GET", target, nil)
	if err != nil {
		t.Fatal(err)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = resp.Body.Close() })
	if ct := resp.Header.Get("Content-Type"); !strings.HasPrefix(ct, "text/event-stream") {
		t.Fatalf("content type = %q", ct)
	}

	frames := make(chan string, 32)
	go func() {
		defer close(frames)
		scanner := bufio.NewScanner(resp.Body)
		scanner.Buffer(make([]byte, 0, 64*1024), 1<<20)
		for scanner.Scan() {
			line := scanner.Text()
			if data, ok := strings.CutPrefix(line, "data: "); ok && data != "" {
				select {
				case frames <- data:
				default:
				}
			}
		}
	}()
	return frames
}

func TestGitLogWatchPushesNewCommits(t *testing.T) {
	repo := t.TempDir()
	gitRun(t, repo, "init", "-q", "-b", "main")
	writeFile(t, repo, "a.txt", "one\n")
	gitRun(t, repo, "add", ".")
	gitRun(t, repo, "commit", "-q", "-m", "first")

	frames := startGitLogWatch(t, repo)

	// The subscription itself must deliver a snapshot, so a client never has to
	// fetch before rendering.
	first := waitFrame(t, frames, "initial snapshot")
	if !strings.Contains(first, "first") {
		t.Fatalf("initial snapshot missing the commit: %s", first)
	}

	// A commit made with no client involved must arrive on its own.
	writeFile(t, repo, "a.txt", "one\ntwo\n")
	gitRun(t, repo, "commit", "-q", "-am", "second")

	deadline := time.After(10 * time.Second)
	for {
		select {
		case frame, ok := <-frames:
			if !ok {
				t.Fatal("stream closed before the new commit arrived")
			}
			if strings.Contains(frame, "second") {
				return
			}
		case <-deadline:
			t.Fatal("new commit never pushed")
		}
	}
}

// waitFrame returns the next data frame, failing the test if none arrives.
func waitFrame(t *testing.T, frames <-chan string, what string) string {
	t.Helper()
	select {
	case frame, ok := <-frames:
		if !ok {
			t.Fatalf("stream closed before %s", what)
		}
		return frame
	case <-time.After(10 * time.Second):
		t.Fatalf("timed out waiting for %s", what)
		return ""
	}
}
