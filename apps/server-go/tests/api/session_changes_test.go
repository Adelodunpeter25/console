// Session file changes migration coverage: proto-built rows must match the
// shared golden fixtures, and the changes routes keep their validation.
package tests

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/MoeForge/moego/json"

	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

func changesFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "session", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func TestFileChangeProtoMatchesFixtures(t *testing.T) {
	diff := "--- a\n"
	check := func(name string, msg proto.Message) {
		t.Helper()
		raw, err := protojson.Marshal(msg)
		if err != nil {
			t.Fatal(err)
		}
		if compactJSON(t, raw) != changesFixture(t, name) {
			t.Fatalf("%s drifted:\n got %s\nwant %s", name, compactJSON(t, raw), changesFixture(t, name))
		}
	}

	row := &consolev1.SessionFileChange{
		Path: "src/a.ts", TurnIndex: 3, Status: "modified",
		Additions: 10, Deletions: 2, DiffText: &diff,
		Reviewed: true, UpdatedAt: 1700000000000, UserMessageId: "msg_1",
		ToolCallId: strptr("call_1"),
		ParsedDiff: &consolev1.ParsedDiff{},
		IconKey:    strptr("typescript"),
	}
	elements := []json.RawMessage{json.RawMessage(compactJSON(t, mustProtoBytes(t, row)))}
	encoded, err := json.Marshal(elements)
	if err != nil {
		t.Fatal(err)
	}
	if strings.TrimSpace(string(encoded)) != changesFixture(t, "changes.json") {
		t.Fatalf("changes drifted:\n got %s\nwant %s", encoded, changesFixture(t, "changes.json"))
	}
	check("change_diff.json", &consolev1.SessionFileChangeDiff{DiffText: "--- a\n", ParsedDiff: &consolev1.ParsedDiff{}})

	// Fixture stays parseable with unknown-field tolerance.
	var decoded consolev1.SessionFileChange
	unmarshal := protojson.UnmarshalOptions{DiscardUnknown: true}
	if err := unmarshal.Unmarshal([]byte(changesFixture(t, "changes.json")[1:len(changesFixture(t, "changes.json"))-1]), &decoded); err != nil {
		t.Fatal(err)
	}
	if decoded.GetTurnIndex() != 3 || decoded.GetAdditions() != 10 || decoded.GetUserMessageId() != "msg_1" || decoded.GetToolCallId() != "call_1" {
		t.Fatalf("decoded: %+v", &decoded)
	}
}
