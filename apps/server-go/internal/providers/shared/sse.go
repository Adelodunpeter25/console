// Shared SSE parsing for provider event streams: each `data: {...}` line
// yields a JSON object; [DONE]/blank/malformed lines are skipped.
package shared

import (
	"bufio"
	"context"
	"io"
	"strings"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/slowpath"
)

// ParseSSE yields JSON objects from data: lines, skipping [DONE]/blanks.
func ParseSSE(ctx context.Context, r io.Reader, source slowpath.Source, handle func(map[string]any) error) error {
	watch := slowpath.Begin()
	defer watch.Finish(source, "provider-stream")

	scanner := bufio.NewScanner(r)
	scanner.Buffer(make([]byte, 64*1024), 1024*1024)
	for scanner.Scan() {
		select {
		case <-ctx.Done():
			return ctx.Err()
		default:
		}
		line := strings.TrimSpace(scanner.Text())
		if !strings.HasPrefix(line, "data:") {
			continue
		}
		payload := strings.TrimSpace(strings.TrimPrefix(line, "data:"))
		if payload == "" || payload == "[DONE]" {
			continue
		}
		decodeStart := time.Now()
		var event map[string]any
		decodeErr := json.Unmarshal([]byte(payload), &event)
		watch.Decode(time.Since(decodeStart))
		if decodeErr != nil {
			continue
		}
		if err := handle(event); err != nil {
			return err
		}
		watch.Frame()
	}
	return scanner.Err()
}
