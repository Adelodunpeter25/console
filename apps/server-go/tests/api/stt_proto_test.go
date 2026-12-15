// Speech-to-text golden fixtures: the Go protobuf types must decode the same
// shared JSON the Rust and Kotlin clients decode.
package tests

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"google.golang.org/protobuf/encoding/protojson"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

func sttFixture(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "proto", "testdata", "stt", name))
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(raw))
}

func decodeSttStatus(t *testing.T, name string) *consolev1.SttStatus {
	t.Helper()
	var msg consolev1.SttStatus
	if err := protojson.Unmarshal([]byte(sttFixture(t, name)), &msg); err != nil {
		t.Fatalf("decode %s: %v", name, err)
	}
	return &msg
}

func TestSttProtoMatchesFixture(t *testing.T) {
	configured := decodeSttStatus(t, "status_configured.json")
	if !configured.GetConfigured() || configured.GetSource() != "stored" {
		t.Fatalf("configured status: %s", configured)
	}
	if configured.GetModel() != "@cf/openai/whisper-large-v3-turbo" || configured.GetMaxAudioBytes() != 4_194_304 {
		t.Fatalf("static fields: %s", configured)
	}
	if len(configured.GetAccounts()) != 1 || configured.GetAccounts()[0].GetProvider() != "cloudflare" || !configured.GetAccounts()[0].GetActive() {
		t.Fatalf("cloudflare account: %s", configured.GetAccounts())
	}

	unconfigured := decodeSttStatus(t, "status_unconfigured.json")
	if unconfigured.GetConfigured() || len(unconfigured.GetAccounts()) != 0 {
		t.Fatalf("unconfigured status: %s", unconfigured)
	}

	multi := decodeSttStatus(t, "status_multi.json")
	if len(multi.GetAccounts()) != 3 || multi.GetModel() != "gpt-transcribe" {
		t.Fatalf("multi-provider status: %s", multi)
	}
	if multi.GetAccounts()[0].GetProvider() != "cloudflare" || multi.GetAccounts()[0].GetActive() {
		t.Fatalf("inactive account: %s", multi.GetAccounts()[0])
	}
	if multi.GetAccounts()[1].GetProvider() != "groq" || multi.GetAccounts()[1].GetActive() || multi.GetAccounts()[1].GetAccountId() != "" {
		t.Fatalf("inactive groq account: %s", multi.GetAccounts()[1])
	}
	if multi.GetAccounts()[2].GetProvider() != "openai" || !multi.GetAccounts()[2].GetActive() || multi.GetAccounts()[2].GetAccountId() != "" {
		t.Fatalf("active openai account: %s", multi.GetAccounts()[2])
	}
}
