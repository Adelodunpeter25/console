// Queued prompts migration coverage: proto-built rows must match the shared
// golden fixture, and the queue routes keep their validation.
package tests

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

func queueFixture(t *testing.T) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "session", "queue.json"))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func TestQueuedPromptProtoMatchesFixture(t *testing.T) {
	dims := &consolev1.BrowserAnnotationRect{X: 1, Y: 2, Width: 3, Height: 4}
	msg := &consolev1.QueuedPrompt{
		Id: "q1", SessionId: "s1", Prompt: "fix it",
		ContextFiles: []string{"a.ts"},
		Attachments:  []*consolev1.ImageAttachment{{Data: "aGk=", MimeType: "image/png"}},
		Annotations: []*consolev1.BrowserAnnotation{{
			Id: "an1", Url: "https://x", Selector: "#b", HtmlSnippet: "<b>",
			Dimensions: dims, ComputedStyles: map[string]string{"color": "red"},
			UserComment: "look",
		}},
		ModelId: &[]string{"m"}[0], Provider: &[]string{"p"}[0],
		ApprovalMode: &[]string{"auto"}[0], CreatedAt: "2024-05-01T12:00:00Z",
	}
	raw, err := protojson.Marshal(msg)
	if err != nil {
		t.Fatal(err)
	}
	if compactJSON(t, raw) != queueFixture(t) {
		t.Fatalf("queue drifted:\n got %s\nwant %s", compactJSON(t, raw), queueFixture(t))
	}

	// Fixture stays parseable with unknown-field tolerance.
	var decoded consolev1.QueuedPrompt
	if err := (protojson.UnmarshalOptions{DiscardUnknown: true}).Unmarshal([]byte(queueFixture(t)), &decoded); err != nil {
		t.Fatal(err)
	}
	if decoded.GetPrompt() != "fix it" || len(decoded.GetAnnotations()) != 1 {
		t.Fatalf("decoded: %+v", &decoded)
	}

	// Minimal row omits every optional/repeated key, like the old omitempty.
	var _ proto.Message = msg
	minimal, err := protojson.Marshal(&consolev1.QueuedPrompt{Id: "q", SessionId: "s", Prompt: "hi", CreatedAt: "2024-05-01T12:00:00Z"})
	if err != nil {
		t.Fatal(err)
	}
	if compactJSON(t, minimal) != `{"id":"q","sessionId":"s","prompt":"hi","createdAt":"2024-05-01T12:00:00Z"}` {
		t.Fatalf("minimal shape: %s", minimal)
	}
}
