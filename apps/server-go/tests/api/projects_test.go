// Projects migration coverage: proto-built payloads must match the shared
// golden fixtures, timestamps encode as protojson strings, and CRUD keeps
// its validation semantics.
package tests

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"google.golang.org/protobuf/encoding/protojson"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

func projectFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "projects", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func TestProjectProtoMatchesFixture(t *testing.T) {
	// Canonical encoding of a fixed message must equal the fixture: this is
	// the shape all three clients decode.
	raw, err := protojson.Marshal(&consolev1.ProjectInfo{
		Id: "p1", Name: "demo", Path: "/tmp/demo",
		CreatedAt: 1700000000000, UpdatedAt: 1700000000001,
	})
	if err != nil {
		t.Fatal(err)
	}
	if compactJSON(t, raw) != projectFixture(t, "project.json") {
		t.Fatalf("project bytes drifted:\n got %s\nwant %s", compactJSON(t, raw), projectFixture(t, "project.json"))
	}

	// Fixtures must stay parseable with unknown-field tolerance.
	var decoded consolev1.ProjectInfo
	unmarshal := protojson.UnmarshalOptions{DiscardUnknown: true}
	if err := unmarshal.Unmarshal([]byte(projectFixture(t, "project.json")), &decoded); err != nil {
		t.Fatal(err)
	}
	if decoded.GetCreatedAt() != 1700000000000 || decoded.GetName() != "demo" {
		t.Fatalf("decoded: %+v", &decoded)
	}
	var deleted consolev1.DeleteProjectResponse
	if err := unmarshal.Unmarshal([]byte(projectFixture(t, "delete.json")), &deleted); err != nil {
		t.Fatal(err)
	}
	if !deleted.GetDeleted() || deleted.GetId() != "p1" {
		t.Fatalf("decoded: %+v", &deleted)
	}
}

func TestProjectProtoCarriesTheProjectKey(t *testing.T) {
	raw, err := protojson.Marshal(&consolev1.ProjectInfo{
		Id: "p1", Name: "demo", Path: "/tmp/demo",
		CreatedAt: 1700000000000, UpdatedAt: 1700000000001,
		ProjectKey: "remote:github.com/owner/repo", Branch: "main",
	})
	if err != nil {
		t.Fatal(err)
	}
	if compactJSON(t, raw) != projectFixture(t, "project_keyed.json") {
		t.Fatalf("keyed project bytes drifted:\n got %s\nwant %s", compactJSON(t, raw), projectFixture(t, "project_keyed.json"))
	}
	// A server that predates the field sends none; it must still decode.
	var old consolev1.ProjectInfo
	if err := (protojson.UnmarshalOptions{DiscardUnknown: true}).Unmarshal([]byte(projectFixture(t, "project.json")), &old); err != nil {
		t.Fatal(err)
	}
	if old.GetProjectKey() != "" {
		t.Fatalf("an older server's project has no key: %q", old.GetProjectKey())
	}
}
