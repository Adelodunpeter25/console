// Saved prompts use the shared protobuf schema. The fixture exercises an
// enabled prompt and a disabled one, where protojson omits the false flag.
package tests

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"google.golang.org/protobuf/encoding/protojson"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

func promptFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "prompts", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func TestPromptProtoFixture(t *testing.T) {
	fixture := promptFixture(t, "list.json")
	prompts := []*consolev1.Prompt{
		{Id: "prompt_1", Name: "Release notes", Content: "Write release notes for the merged pull requests, grouped by area.", Enabled: true, CreatedAt: 1700000000000, UpdatedAt: 1700000000001},
		{Id: "prompt_2", Name: "Push branch", Content: "Push the current branch and open a draft pull request.", CreatedAt: 1700000000002, UpdatedAt: 1700000000003},
		{Id: "prompt_3", Name: "Project notes", Content: "Summarize the current project's open pull requests.", Enabled: true, CreatedAt: 1700000000004, UpdatedAt: 1700000000005, ProjectId: "project_1"},
	}
	items := make([]json.RawMessage, 0, len(prompts))
	for _, p := range prompts {
		raw, err := protojson.Marshal(p)
		if err != nil {
			t.Fatal(err)
		}
		items = append(items, json.RawMessage(compactJSON(t, raw)))
	}
	encoded, err := json.Marshal(items)
	if err != nil {
		t.Fatal(err)
	}
	if string(encoded) != fixture {
		t.Fatalf("list.json drifted:\n got %s\nwant %s", encoded, fixture)
	}

	var wire []json.RawMessage
	if err := json.Unmarshal([]byte(fixture), &wire); err != nil {
		t.Fatal(err)
	}
	for i, raw := range wire {
		var decoded consolev1.Prompt
		if err := (protojson.UnmarshalOptions{DiscardUnknown: true}).Unmarshal(raw, &decoded); err != nil {
			t.Fatal(err)
		}
		if decoded.GetId() != prompts[i].Id || decoded.GetName() != prompts[i].Name ||
			decoded.GetContent() != prompts[i].Content || decoded.GetEnabled() != prompts[i].Enabled ||
			decoded.GetProjectId() != prompts[i].ProjectId {
			t.Fatalf("decoded[%d]: %+v", i, &decoded)
		}
	}
}
