// Event bus envelope coverage: the golden fixtures must decode with the
// generated types and re-encode byte-for-byte, so Go, Rust and Kotlin share
// one wire shape.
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

func eventsFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "events", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func TestBusEventFixturesRoundTrip(t *testing.T) {
	unmarshal := protojson.UnmarshalOptions{DiscardUnknown: false}
	marshal := protojson.MarshalOptions{}

	check := func(name string, msg proto.Message) {
		t.Helper()
		want := eventsFixture(t, name)
		if err := unmarshal.Unmarshal([]byte(want), msg); err != nil {
			t.Fatalf("%s: decode: %v", name, err)
		}
		got, err := marshal.Marshal(msg)
		if err != nil {
			t.Fatalf("%s: encode: %v", name, err)
		}
		if compactJSON(t, got) != want {
			t.Fatalf("%s drifted:\n got %s\nwant %s", name, got, want)
		}
	}

	check("event.json", &consolev1.BusEvent{})
	check("event_created.json", &consolev1.BusEvent{})
	check("reset.json", &consolev1.BusReset{})

	var full consolev1.BusEvent
	if err := unmarshal.Unmarshal([]byte(eventsFixture(t, "event.json")), &full); err != nil {
		t.Fatal(err)
	}
	if full.Seq != 1042 || full.Version != 1754300000123 {
		t.Fatalf("numbers must decode from their quoted form: %+v", &full)
	}
	if full.Entity != "session" || full.Id != "sess_abc" || full.Op != "updated" {
		t.Fatalf("identity fields: %+v", &full)
	}
	if full.GetProjectId() != "proj_1" || full.GetOrigin() != "dev_desktop" {
		t.Fatalf("optional fields: %+v", &full)
	}
	if full.GetData() != `{"title":"Fix login"}` {
		t.Fatalf("data should carry raw JSON text: %q", full.GetData())
	}

	var minimal consolev1.BusEvent
	if err := unmarshal.Unmarshal([]byte(eventsFixture(t, "event_created.json")), &minimal); err != nil {
		t.Fatal(err)
	}
	if minimal.ProjectId != nil || minimal.Origin != nil || minimal.Data != nil {
		t.Fatalf("absent optionals must stay unset: %+v", &minimal)
	}
}
