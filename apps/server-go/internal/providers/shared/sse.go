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

// SSEMaxEventBytes is the largest single event a provider stream may carry. An
// event repeating a whole written file runs to several megabytes.
const SSEMaxEventBytes = 32 << 20

// ParseSSE yields JSON objects from data: lines, skipping blanks. done reports
// whether the provider sent its [DONE] marker.
func ParseSSE(ctx context.Context, r io.Reader, source slowpath.Source, handle func(map[string]any) error) (done bool, err error) {
	watch := slowpath.Begin()
	defer watch.Finish(source, "provider-stream")

	scanner := bufio.NewScanner(r)
	scanner.Buffer(make([]byte, 64*1024), SSEMaxEventBytes)
	for scanner.Scan() {
		select {
		case <-ctx.Done():
			return done, ctx.Err()
		default:
		}
		line := strings.TrimSpace(scanner.Text())
		if !strings.HasPrefix(line, "data:") {
			continue
		}
		payload := strings.TrimSpace(strings.TrimPrefix(line, "data:"))
		if payload == "[DONE]" {
			done = true
			continue
		}
		if payload == "" {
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
			return done, err
		}
		watch.Frame()
	}
	return done, scanner.Err()
}
