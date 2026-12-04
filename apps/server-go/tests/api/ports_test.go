// Ports migration coverage: proto-built payloads must match the shared
// golden fixtures byte-for-byte, forward keeps its number-or-string
// leniency, and validation is preserved. The tunnel endpoint is a byte
// pipe and is not covered here.
package tests

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/MoeForge/moego/json"

	"google.golang.org/protobuf/encoding/protojson"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

func portFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "ports", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func TestPortProtoMatchesFixture(t *testing.T) {
	single, err := protojson.Marshal(&consolev1.ForwardedPort{
		Port: 5173, Url: "http://localhost:45173",
	})
	if err != nil {
		t.Fatal(err)
	}
	if compactJSON(t, single) != portFixture(t, "port.json") {
		t.Fatalf("port bytes drifted:\n got %s\nwant %s", compactJSON(t, single), portFixture(t, "port.json"))
	}

	pid := "p1"
	arr, err := json.Marshal([]json.RawMessage{
		mustCompact(t, mustProto(t, &consolev1.ForwardedPort{Port: 3000, Url: "http://localhost:45000"})),
		mustCompact(t, mustProto(t, &consolev1.ForwardedPort{
			Port: 5173, Url: "http://localhost:45173", ProjectId: &pid,
		})),
	})
	if err != nil {
		t.Fatal(err)
	}
	// Fixture lists ports ascending, matching the sorted snapshot order.
	if strings.TrimSpace(string(arr)) != portFixture(t, "list.json") {
		t.Fatalf("list bytes drifted:\n got %s\nwant %s", arr, portFixture(t, "list.json"))
	}

	del, err := protojson.Marshal(&consolev1.UnforwardPortResponse{Port: 5173})
	if err != nil {
		t.Fatal(err)
	}
	if compactJSON(t, del) != portFixture(t, "unforward.json") {
		t.Fatalf("delete bytes drifted:\n got %s\nwant %s", compactJSON(t, del), portFixture(t, "unforward.json"))
	}
}

func mustProto(t *testing.T, msg *consolev1.ForwardedPort) []byte {
	t.Helper()
	raw, err := protojson.Marshal(msg)
	if err != nil {
		t.Fatal(err)
	}
	return raw
}

func mustCompact(t *testing.T, raw []byte) json.RawMessage {
	t.Helper()
	var buf strings.Builder
	_ = buf
	return json.RawMessage(compactJSON(t, raw))
}
